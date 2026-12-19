use std::ffi::{CStr, CString, c_char, c_int};
use std::path::Path;
use std::ptr;

use thiserror::Error;
use tvos_protocol::{CommandErrorCode, PlayerControlError};

const TVOS_WV_OK: c_int = 0;
const TVOS_WV_ERR_INVALID_ARG: c_int = -1;
const TVOS_WV_ERR_CDM_NOT_FOUND: c_int = -2;
const TVOS_WV_ERR_CDM_SYMBOL_MISSING: c_int = -3;
const TVOS_WV_ERR_INVALID_KEY: c_int = -4;
const TVOS_WV_ERR_INVALID_IV: c_int = -5;
const TVOS_WV_ERR_KEY_NOT_SET: c_int = -6;
const TVOS_WV_ERR_INVALID_BUFFER: c_int = -7;

#[repr(C)]
struct TvosWvContext {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn tvos_wv_open_widevine(cdm_path: *const c_char, out_err: *mut c_int) -> *mut TvosWvContext;
    fn tvos_wv_open_test() -> *mut TvosWvContext;
    fn tvos_wv_set_key(
        ctx: *mut TvosWvContext,
        key: *const u8,
        key_len: usize,
        iv: *const u8,
        iv_len: usize,
    ) -> c_int;
    fn tvos_wv_decrypt(
        ctx: *mut TvosWvContext,
        in_buf: *const u8,
        in_len: usize,
        out_buf: *mut u8,
        out_cap: usize,
        out_written: *mut usize,
    ) -> c_int;
    fn tvos_wv_has_cdm(ctx: *const TvosWvContext) -> c_int;
    fn tvos_wv_last_error(ctx: *const TvosWvContext) -> *const c_char;
    fn tvos_wv_destroy(ctx: *mut TvosWvContext);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WvMode {
    WidevineDlopen,
    TestClearkeyXor,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WvError {
    #[error("Widevine CDM library not found or failed to load: {0}")]
    CdmNotFound(String),
    #[error("Widevine CDM symbol missing in loaded library")]
    CdmSymbolMissing,
    #[error("invalid DRM decryption key: {0}")]
    InvalidKey(String),
    #[error("invalid DRM initialization vector: {0}")]
    InvalidIv(String),
    #[error("DRM decryption key/IV not configured")]
    KeyNotSet,
    #[error("invalid DRM buffer: {0}")]
    InvalidBuffer(String),
    #[error("DRM decryption failed: {0}")]
    DecryptFailed(String),
}

impl From<WvError> for PlayerControlError {
    fn from(err: WvError) -> Self {
        Self {
            code: CommandErrorCode::DrmFailed,
            message: err.to_string(),
        }
    }
}

pub struct WvDecrypter {
    ctx: *mut TvosWvContext,
    mode: WvMode,
}

unsafe impl Send for WvDecrypter {}

impl WvDecrypter {
    pub fn open_widevine(cdm_path: &Path) -> Result<Self, WvError> {
        let path_str = cdm_path
            .to_str()
            .ok_or_else(|| WvError::CdmNotFound("non-UTF-8 CDM path".to_owned()))?;
        let cpath =
            CString::new(path_str).map_err(|_| WvError::CdmNotFound("invalid CDM path".to_owned()))?;
        let mut err: c_int = 0;
        let ctx = unsafe { tvos_wv_open_widevine(cpath.as_ptr(), &mut err) };
        if ctx.is_null() {
            return Err(match err {
                TVOS_WV_ERR_CDM_SYMBOL_MISSING => WvError::CdmSymbolMissing,
                TVOS_WV_ERR_CDM_NOT_FOUND => WvError::CdmNotFound(path_str.to_owned()),
                _ => WvError::DecryptFailed("failed to initialize Widevine CDM".to_owned()),
            });
        }
        Ok(Self {
            ctx,
            mode: WvMode::WidevineDlopen,
        })
    }

    pub fn new_test_decryptor() -> Result<Self, WvError> {
        let ctx = unsafe { tvos_wv_open_test() };
        if ctx.is_null() {
            return Err(WvError::DecryptFailed(
                "failed to allocate ClearKey test decryptor".to_owned(),
            ));
        }
        Ok(Self {
            ctx,
            mode: WvMode::TestClearkeyXor,
        })
    }

    pub const fn mode(&self) -> WvMode {
        self.mode
    }

    pub fn has_loaded_cdm(&self) -> bool {
        unsafe { tvos_wv_has_cdm(self.ctx) != 0 }
    }

    fn last_error_string(&self) -> String {
        unsafe {
            let ptr = tvos_wv_last_error(self.ctx);
            if ptr.is_null() {
                "unknown DRM error".to_owned()
            } else {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            }
        }
    }

    fn map_rc(&self, rc: c_int) -> WvError {
        let detail = self.last_error_string();
        match rc {
            TVOS_WV_ERR_INVALID_KEY => WvError::InvalidKey(detail),
            TVOS_WV_ERR_INVALID_IV => WvError::InvalidIv(detail),
            TVOS_WV_ERR_KEY_NOT_SET => WvError::KeyNotSet,
            TVOS_WV_ERR_INVALID_BUFFER => WvError::InvalidBuffer(detail),
            TVOS_WV_ERR_CDM_NOT_FOUND => WvError::CdmNotFound(detail),
            TVOS_WV_ERR_CDM_SYMBOL_MISSING => WvError::CdmSymbolMissing,
            TVOS_WV_ERR_INVALID_ARG => WvError::DecryptFailed("invalid argument".to_owned()),
            _ => WvError::DecryptFailed(detail),
        }
    }

    pub fn set_key_iv(&mut self, key: &[u8], iv: &[u8]) -> Result<(), WvError> {
        let rc = unsafe {
            tvos_wv_set_key(
                self.ctx,
                if key.is_empty() {
                    ptr::null()
                } else {
                    key.as_ptr()
                },
                key.len(),
                if iv.is_empty() {
                    ptr::null()
                } else {
                    iv.as_ptr()
                },
                iv.len(),
            )
        };
        if rc == TVOS_WV_OK {
            Ok(())
        } else {
            Err(self.map_rc(rc))
        }
    }

    pub fn decrypt(&mut self, input: &[u8]) -> Result<Vec<u8>, WvError> {
        let mut out = vec![0u8; input.len()];
        let written = self.decrypt_into(input, &mut out)?;
        out.truncate(written);
        Ok(out)
    }

    pub fn decrypt_into(&mut self, input: &[u8], output: &mut [u8]) -> Result<usize, WvError> {
        let mut written: usize = 0;
        let rc = unsafe {
            tvos_wv_decrypt(
                self.ctx,
                if input.is_empty() {
                    ptr::null()
                } else {
                    input.as_ptr()
                },
                input.len(),
                if output.is_empty() {
                    ptr::null_mut()
                } else {
                    output.as_mut_ptr()
                },
                output.len(),
                &mut written,
            )
        };
        if rc == TVOS_WV_OK {
            Ok(written)
        } else {
            Err(self.map_rc(rc))
        }
    }
}

impl Drop for WvDecrypter {
    fn drop(&mut self) {
        if !self.ctx.is_null() {
            unsafe { tvos_wv_destroy(self.ctx) };
            self.ctx = ptr::null_mut();
        }
    }
}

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
const TVOS_WV_ERR_NO_SESSION: c_int = -9;
const TVOS_WV_ERR_LICENSE_REQUIRED: c_int = -10;
const TVOS_WV_ERR_INVALID_SUBSAMPLE: c_int = -11;
const TVOS_WV_ERR_CALLBACK_MISSING: c_int = -12;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CencSubsample {
    pub clear_bytes: u32,
    pub cipher_bytes: u32,
}

#[repr(C)]
struct TvosWvContext {
    _private: [u8; 0],
}

pub type TvosWvDecryptCb = unsafe extern "C" fn(
    *mut std::ffi::c_void, *const u8, usize, *const u8, usize, *const u8, usize,
    *const CencSubsample, usize, *mut u8, usize, *mut usize, *mut c_char, usize,
) -> c_int;
pub type TvosWvDestroyCb = unsafe extern "C" fn(*mut std::ffi::c_void);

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
    fn tvos_wv_set_cdm_callbacks(ctx: *mut TvosWvContext, d: Option<TvosWvDecryptCb>, f: Option<TvosWvDestroyCb>, u: *mut std::ffi::c_void) -> c_int;
    fn tvos_wv_set_session_state(ctx: *mut TvosWvContext, has_session: c_int, has_license: c_int) -> c_int;
    fn tvos_wv_decrypt_cenc(
        ctx: *mut TvosWvContext, kid: *const u8, kid_len: usize, iv: *const u8, iv_len: usize,
        in_b: *const u8, in_len: usize, subs: *const CencSubsample, sub_n: usize,
        out_b: *mut u8, out_cap: usize, out_w: *mut usize,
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
    #[error("Widevine CDM session not created")]
    NoSession,
    #[error("Widevine CDM license not updated")]
    LicenseRequired,
    #[error("invalid CENC subsample layout: {0}")]
    InvalidSubsample(String),
    #[error("Widevine CDM decrypt callback not bound")]
    CallbackMissing,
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
            TVOS_WV_ERR_NO_SESSION => WvError::NoSession,
            TVOS_WV_ERR_LICENSE_REQUIRED => WvError::LicenseRequired,
            TVOS_WV_ERR_INVALID_SUBSAMPLE => WvError::InvalidSubsample(detail),
            TVOS_WV_ERR_CALLBACK_MISSING => WvError::CallbackMissing,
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

    pub fn set_session_state(&mut self, has_session: bool, has_license: bool) -> Result<(), WvError> {
        let rc = unsafe { tvos_wv_set_session_state(self.ctx, c_int::from(has_session), c_int::from(has_license)) };
        if rc == TVOS_WV_OK { Ok(()) } else { Err(self.map_rc(rc)) }
    }

    /// # Safety
    /// `user_data` must remain valid until callbacks are replaced or `WvDecrypter` is dropped.
    pub unsafe fn set_cdm_callbacks(&mut self, decrypt_cb: Option<TvosWvDecryptCb>, destroy_cb: Option<TvosWvDestroyCb>, user_data: *mut std::ffi::c_void) -> Result<(), WvError> {
        let rc = unsafe { tvos_wv_set_cdm_callbacks(self.ctx, decrypt_cb, destroy_cb, user_data) };
        if rc == TVOS_WV_OK { Ok(()) } else { Err(self.map_rc(rc)) }
    }

    pub fn decrypt_cenc(&mut self, key_id: &[u8], iv: &[u8], input: &[u8], subsamples: &[CencSubsample]) -> Result<Vec<u8>, WvError> {
        let (mut out, mut written) = (vec![0u8; input.len()], 0usize);
        let rc = unsafe {
            tvos_wv_decrypt_cenc(
                self.ctx,
                if key_id.is_empty() { ptr::null() } else { key_id.as_ptr() }, key_id.len(),
                if iv.is_empty() { ptr::null() } else { iv.as_ptr() }, iv.len(),
                if input.is_empty() { ptr::null() } else { input.as_ptr() }, input.len(),
                if subsamples.is_empty() { ptr::null() } else { subsamples.as_ptr() }, subsamples.len(),
                if out.is_empty() { ptr::null_mut() } else { out.as_mut_ptr() }, out.len(), &mut written,
            )
        };
        if rc == TVOS_WV_OK { out.truncate(written); Ok(out) } else { Err(self.map_rc(rc)) }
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

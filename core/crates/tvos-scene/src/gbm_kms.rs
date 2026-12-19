use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::marker::PhantomData;
use std::path::Path;
use std::ptr;

use crate::error::SceneError;

#[repr(C)]
struct TvosGbmKmsSurface {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn tvos_gbm_kms_create(
        drm_device_path: *const c_char,
        out_surface: *mut *mut TvosGbmKmsSurface,
        out_errno: *mut c_int,
    ) -> c_int;
    fn tvos_gbm_kms_make_current(surf: *mut TvosGbmKmsSurface) -> c_int;
    fn tvos_gbm_kms_present(surf: *mut TvosGbmKmsSurface, out_errno: *mut c_int) -> c_int;
    fn tvos_gbm_kms_width(surf: *const TvosGbmKmsSurface) -> u32;
    fn tvos_gbm_kms_height(surf: *const TvosGbmKmsSurface) -> u32;
    fn tvos_gbm_kms_get_proc_address(name: *const c_char) -> *const c_void;
    fn tvos_gbm_kms_destroy(surf: *mut TvosGbmKmsSurface);
}

/// Live DRM/KMS + GBM + EGL_PLATFORM_GBM_KHR transparent ARGB8888 UI scanout surface.
pub struct GbmKmsDisplaySurface {
    raw: *mut TvosGbmKmsSurface,
    _not_sync: PhantomData<*mut ()>,
}

impl GbmKmsDisplaySurface {
    /// Opens a DRM/KMS node (e.g. `/dev/dri/card0`) and binds an ARGB8888 GBM/EGL scanout surface.
    pub fn open(drm_device: impl AsRef<Path>) -> Result<Self, SceneError> {
        let path_str = drm_device.as_ref().to_string_lossy();
        let c_path = CString::new(path_str.as_ref()).map_err(|_| SceneError::DrmKms {
            code: -1,
            errno: 22,
            message: "DRM device path contains interior NUL byte".to_owned(),
        })?;
        let mut raw: *mut TvosGbmKmsSurface = ptr::null_mut();
        let mut err: c_int = 0;
        let rc = unsafe { tvos_gbm_kms_create(c_path.as_ptr(), &mut raw, &mut err) };
        if rc != 0 || raw.is_null() {
            return Err(SceneError::DrmKms {
                code: rc,
                errno: err,
                message: format!(
                    "failed to initialize DRM/KMS GBM surface on {}",
                    drm_device.as_ref().display()
                ),
            });
        }
        Ok(Self {
            raw,
            _not_sync: PhantomData,
        })
    }

    pub fn width(&self) -> u32 {
        unsafe { tvos_gbm_kms_width(self.raw) }
    }

    pub fn height(&self) -> u32 {
        unsafe { tvos_gbm_kms_height(self.raw) }
    }

    pub fn make_current(&self) -> Result<(), SceneError> {
        let rc = unsafe { tvos_gbm_kms_make_current(self.raw) };
        if rc != 0 {
            return Err(SceneError::DrmKms {
                code: rc,
                errno: 0,
                message: "eglMakeCurrent failed on GBM/KMS surface".to_owned(),
            });
        }
        Ok(())
    }

    pub fn present(&self) -> Result<(), SceneError> {
        let mut err: c_int = 0;
        let rc = unsafe { tvos_gbm_kms_present(self.raw, &mut err) };
        if rc != 0 {
            return Err(SceneError::DrmKms {
                code: rc,
                errno: err,
                message: "DRM/KMS page flip failed".to_owned(),
            });
        }
        Ok(())
    }

    pub fn get_proc_address(&self, name: &CStr) -> *const c_void {
        unsafe { tvos_gbm_kms_get_proc_address(name.as_ptr()) }
    }
}

impl Drop for GbmKmsDisplaySurface {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe {
                tvos_gbm_kms_destroy(self.raw);
            }
            self.raw = ptr::null_mut();
        }
    }
}

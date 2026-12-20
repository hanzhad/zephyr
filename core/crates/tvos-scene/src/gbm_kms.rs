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
    fn tvos_gbm_kms_completed_flips(surf: *const TvosGbmKmsSurface) -> u64;
    fn tvos_gbm_kms_page_flip_pending(surf: *const TvosGbmKmsSurface) -> c_int;
    fn tvos_gbm_kms_drm_fd(surf: *const TvosGbmKmsSurface) -> c_int;
    fn tvos_gbm_kms_get_proc_address(name: *const c_char) -> *const c_void;
    fn tvos_gbm_kms_destroy(surf: *mut TvosGbmKmsSurface);
}

/// Deterministic KMS page-flip buffer ownership tracker.
///
/// Mirrors the C `tvos_gbm_kms_present` contract: a previous GBM buffer object is released
/// only after `DRM_MODE_PAGE_FLIP_EVENT` completes via `drmHandleEvent`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PageFlipTracker {
    active_bo_id: Option<u64>,
    pending_bo_id: Option<u64>,
    completed_flips: u64,
}

impl PageFlipTracker {
    pub const fn new() -> Self {
        Self {
            active_bo_id: None,
            pending_bo_id: None,
            completed_flips: 0,
        }
    }

    pub fn set_initial_bo(&mut self, bo_id: u64) {
        self.active_bo_id = Some(bo_id);
        self.pending_bo_id = None;
    }

    pub fn begin_flip(&mut self, next_bo_id: u64) -> Result<(), SceneError> {
        if self.pending_bo_id.is_some() {
            return Err(SceneError::DrmKms {
                code: -6,
                errno: 16,
                message: "DRM/KMS page flip already pending".to_owned(),
            });
        }
        self.pending_bo_id = Some(next_bo_id);
        Ok(())
    }

    /// Completes the in-flight page flip and returns the previous BO id ready for release.
    pub fn complete_flip(&mut self) -> Option<u64> {
        let next = self.pending_bo_id.take()?;
        let previous = self.active_bo_id.replace(next);
        self.completed_flips = self.completed_flips.saturating_add(1);
        previous
    }

    /// Aborts a failed or timed-out page flip and returns the pending BO id to release.
    pub fn abort_flip(&mut self) -> Option<u64> {
        self.pending_bo_id.take()
    }

    pub const fn is_pending(&self) -> bool {
        self.pending_bo_id.is_some()
    }

    pub const fn completed_flips(&self) -> u64 {
        self.completed_flips
    }

    pub const fn active_bo_id(&self) -> Option<u64> {
        self.active_bo_id
    }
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

    pub fn completed_flips(&self) -> u64 {
        unsafe { tvos_gbm_kms_completed_flips(self.raw) }
    }

    pub fn is_page_flip_pending(&self) -> bool {
        unsafe { tvos_gbm_kms_page_flip_pending(self.raw) != 0 }
    }

    pub fn drm_fd(&self) -> i32 {
        unsafe { tvos_gbm_kms_drm_fd(self.raw) }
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

use std::ffi::{CStr, c_int, c_void};
use std::marker::PhantomData;
use std::ptr;

use crate::error::SceneError;

#[repr(C)]
struct TvosEglContext {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn tvos_egl_create_headless(out_ctx: *mut *mut TvosEglContext, out_err: *mut c_int) -> c_int;
    fn tvos_egl_make_current(ctx: *mut TvosEglContext) -> c_int;
    fn tvos_egl_is_surfaceless(ctx: *const TvosEglContext) -> c_int;
    fn tvos_egl_get_proc_address(name: *const std::ffi::c_char) -> *const c_void;
    fn tvos_egl_destroy(ctx: *mut TvosEglContext);
}

/// Headless EGL 1.5 + OpenGL ES 3.0 context (`EGL_PLATFORM_SURFACELESS_MESA` with pbuffer fallback).
pub struct HeadlessEglContext {
    raw: *mut TvosEglContext,
    // EGL contexts are thread-affine; prevent accidental Sync sharing across threads.
    _not_sync: PhantomData<*mut ()>,
}

impl HeadlessEglContext {
    /// Creates and binds a headless EGL 1.5 / OpenGL ES 3.0 context.
    pub fn new() -> Result<Self, SceneError> {
        let mut raw: *mut TvosEglContext = ptr::null_mut();
        let mut err: c_int = 0;
        let rc = unsafe { tvos_egl_create_headless(&mut raw, &mut err) };
        if rc != 0 || raw.is_null() {
            return Err(SceneError::Egl {
                code: rc,
                egl_error: err as u32,
                message: "failed to create headless EGL 1.5 / GLES 3.0 context".to_owned(),
            });
        }
        Ok(Self {
            raw,
            _not_sync: PhantomData,
        })
    }

    pub fn make_current(&self) -> Result<(), SceneError> {
        let rc = unsafe { tvos_egl_make_current(self.raw) };
        if rc != 0 {
            return Err(SceneError::Egl {
                code: rc,
                egl_error: 0,
                message: "eglMakeCurrent failed".to_owned(),
            });
        }
        Ok(())
    }

    pub fn is_surfaceless(&self) -> bool {
        unsafe { tvos_egl_is_surfaceless(self.raw) != 0 }
    }

    pub fn get_proc_address(&self, name: &CStr) -> *const c_void {
        unsafe { tvos_egl_get_proc_address(name.as_ptr()) }
    }
}

impl Drop for HeadlessEglContext {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe {
                tvos_egl_destroy(self.raw);
            }
            self.raw = ptr::null_mut();
        }
    }
}

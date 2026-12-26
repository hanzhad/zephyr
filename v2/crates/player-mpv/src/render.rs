//! OpenGL and software video render bridge over an injectable [`MpvRenderApi`] vtable.

use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::MpvError;

/// Thread-safe OpenGL procedure address resolver passed to `mpv_render_context_create`.
pub type GlProcResolver = Arc<dyn Fn(&str) -> *const c_void + Send + Sync>;

/// Opaque `mpv_render_context` handle matching `libmpv/render.h`.
#[repr(C)]
pub struct MpvRenderContextHandle {
    _private: [u8; 0],
}

/// Backend selected when attaching [`MpvVideoRenderBridge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpvRenderBackend {
    OpenGl,
    Software,
}

/// Target surface passed to [`MpvVideoRenderBridge::render_video`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoRenderTarget {
    GlFbo {
        fbo: u32,
        width: u32,
        height: u32,
    },
    SwRgba {
        pixels: Vec<u8>,
        width: u32,
        height: u32,
        stride: u32,
    },
}

/// Injectable function-pointer table mirroring the `libmpv/render.h` lifecycle.
#[derive(Clone, Copy)]
pub struct MpvRenderApi {
    pub create: unsafe extern "C" fn(
        backend: MpvRenderBackend,
        resolver: Option<&GlProcResolver>,
    ) -> Result<*mut MpvRenderContextHandle, c_int>,
    pub set_update_callback: unsafe extern "C" fn(
        ctx: *mut MpvRenderContextHandle,
        cb: Option<unsafe extern "C" fn(*mut c_void)>,
        cb_ctx: *mut c_void,
    ),
    pub render: unsafe extern "C" fn(
        ctx: *mut MpvRenderContextHandle,
        target: &VideoRenderTarget,
    ) -> c_int,
    pub free: unsafe extern "C" fn(ctx: *mut MpvRenderContextHandle),
}

struct ActiveRenderContext {
    ptr: *mut MpvRenderContextHandle,
    cb_ctx: *const AtomicBool,
}

// SAFETY: Access to `ActiveRenderContext` is serialized behind `MpvVideoRenderBridge::state`.
unsafe impl Send for ActiveRenderContext {}

/// Bridges `libmpv` render callbacks and frame presentation for OpenGL and software targets.
pub struct MpvVideoRenderBridge {
    api: MpvRenderApi,
    state: Mutex<Option<ActiveRenderContext>>,
    pending_frame: Arc<AtomicBool>,
}

impl MpvVideoRenderBridge {
    /// Creates a detached render bridge backed by `api`.
    pub fn from_api(api: MpvRenderApi) -> Self {
        Self {
            api,
            state: Mutex::new(None),
            pending_frame: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Attaches an OpenGL render context, freeing any previously attached context first.
    pub fn attach_gl(&self, resolver: GlProcResolver) -> Result<(), MpvError> {
        self.attach(MpvRenderBackend::OpenGl, Some(&resolver))
    }

    /// Attaches a software RGBA render context, freeing any previously attached context first.
    pub fn attach_sw(&self) -> Result<(), MpvError> {
        self.attach(MpvRenderBackend::Software, None)
    }

    fn attach(
        &self,
        backend: MpvRenderBackend,
        resolver: Option<&GlProcResolver>,
    ) -> Result<(), MpvError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.detach_locked(&mut guard);

        // SAFETY: `api.create` returns a valid owned handle or an error code.
        let ptr = unsafe { (self.api.create)(backend, resolver) }.map_err(|rc| {
            MpvError::Driver(format!("mpv_render_context_create({backend:?}) failed: {rc}"))
        })?;
        if ptr.is_null() {
            return Err(MpvError::Driver(format!(
                "mpv_render_context_create({backend:?}) returned null"
            )));
        }

        let cb_ctx = Arc::into_raw(Arc::clone(&self.pending_frame));
        // SAFETY: `ptr` is valid and `cb_ctx` stays alive until `detach_locked` reclaims it.
        unsafe {
            (self.api.set_update_callback)(
                ptr,
                Some(update_trampoline),
                cb_ctx.cast_mut().cast::<c_void>(),
            );
        }
        self.pending_frame.store(false, Ordering::Release);
        *guard = Some(ActiveRenderContext { ptr, cb_ctx });
        Ok(())
    }

    /// Returns `true` if `libmpv` has signaled a new frame waiting to be rendered.
    pub fn has_pending_frame(&self) -> bool {
        self.pending_frame.load(Ordering::Acquire)
    }

    /// Renders the current video frame into `target`.
    ///
    /// Returns `Ok(false)` when detached, or `Ok(true)` when a frame was submitted.
    pub fn render_video(&self, target: VideoRenderTarget) -> Result<bool, MpvError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(active) = guard.as_ref() else {
            return Ok(false);
        };
        // SAFETY: `active.ptr` is valid while `guard` is held.
        let rc = unsafe { (self.api.render)(active.ptr, &target) };
        if rc < 0 {
            return Err(MpvError::Driver(format!("mpv_render_context_render failed: {rc}")));
        }
        self.pending_frame.store(false, Ordering::Release);
        Ok(true)
    }

    /// Detaches and frees the active render context, if any.
    pub fn detach(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.detach_locked(&mut guard);
    }

    fn detach_locked(&self, guard: &mut Option<ActiveRenderContext>) {
        if let Some(active) = guard.take() {
            // SAFETY: Clearing the callback and freeing `active.ptr` happens once under lock,
            // then the cloned `Arc` leaked in `attach` is reclaimed.
            unsafe {
                (self.api.set_update_callback)(active.ptr, None, std::ptr::null_mut());
                (self.api.free)(active.ptr);
                drop(Arc::from_raw(active.cb_ctx));
            }
        }
        self.pending_frame.store(false, Ordering::Release);
    }
}

impl Drop for MpvVideoRenderBridge {
    fn drop(&mut self) {
        self.detach();
    }
}

unsafe extern "C" fn update_trampoline(cb_ctx: *mut c_void) {
    if cb_ctx.is_null() {
        return;
    }
    // SAFETY: `cb_ctx` was produced by `Arc::into_raw` on `pending_frame` and outlives the callback.
    let flag = &*(cb_ctx.cast::<AtomicBool>());
    flag.store(true, Ordering::Release);
}

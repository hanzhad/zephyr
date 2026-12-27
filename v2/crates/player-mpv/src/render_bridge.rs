//! Minimal `mpv` video render bridge implementing [`display::VideoRenderBridge`]
//! for both OpenGL FBO (`"opengl"`) and software RGBA8 (`"sw"`) targets.

use std::sync::{Arc, Mutex, MutexGuard};

use contracts::display::SurfaceError;
use display::{VideoRenderBridge, VideoRenderTarget};

/// Opaque handle representing a backend render context.
pub type RenderContextHandle = usize;

/// Injectable backend API for creating, querying, rendering, clearing, and
/// freeing native render contexts.
pub trait RenderContextApi: Send + Sync {
    /// Creates a new render context for `target_kind` (`"opengl"` or `"sw"`).
    fn create_context(&self, target_kind: &str) -> Result<RenderContextHandle, SurfaceError>;

    /// Releases a previously created render context handle.
    fn free_context(&self, ctx: RenderContextHandle);

    /// Returns `true` if a decoded video frame is ready for `ctx`.
    fn has_frame(&self, ctx: RenderContextHandle) -> bool;

    /// Renders the current frame for `ctx` into `target`.
    /// Returns `Ok(true)` if a frame was drawn, or `Ok(false)` if none was ready.
    fn render_frame(
        &self,
        ctx: RenderContextHandle,
        target: &VideoRenderTarget,
    ) -> Result<bool, SurfaceError>;

    /// Clears the pending frame state for `ctx`.
    fn clear_frame(&self, ctx: RenderContextHandle);
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TargetKind {
    OpenGl,
    Software,
}

impl TargetKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::OpenGl => "opengl",
            Self::Software => "sw",
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct ActiveContext {
    handle: RenderContextHandle,
    kind: TargetKind,
}

/// Thread-safe bridge adapting a [`RenderContextApi`] backend to
/// [`display::VideoRenderBridge`].
pub struct MpvVideoRenderBridge {
    api: Arc<dyn RenderContextApi>,
    active: Mutex<Option<ActiveContext>>,
}

impl MpvVideoRenderBridge {
    /// Creates a new render bridge with no active context attached.
    pub fn new(api: Arc<dyn RenderContextApi>) -> Self {
        Self {
            api,
            active: Mutex::new(None),
        }
    }

    /// Attaches an OpenGL FBO render context (`"opengl"`).
    /// Any previously attached context is freed before creating the new one.
    pub fn attach_gl(&self) -> Result<(), SurfaceError> {
        self.attach(TargetKind::OpenGl)
    }

    /// Attaches a software RGBA8 render context (`"sw"`).
    /// Any previously attached context is freed before creating the new one.
    pub fn attach_sw(&self) -> Result<(), SurfaceError> {
        self.attach(TargetKind::Software)
    }

    /// Returns `true` if an active context exists and reports a ready frame.
    pub fn has_frame(&self) -> bool {
        let guard = self.lock_active();
        let Some(ctx) = guard.as_ref() else {
            return false;
        };
        self.api.has_frame(ctx.handle)
    }

    /// Clears the pending frame on the active context, or does nothing if detached.
    pub fn clear_frame(&self) {
        let guard = self.lock_active();
        let Some(ctx) = guard.as_ref() else {
            return;
        };
        self.api.clear_frame(ctx.handle);
    }

    /// Detaches and frees the active render context, if any.
    pub fn reset(&self) {
        let mut guard = self.lock_active();
        if let Some(ctx) = guard.take() {
            self.api.free_context(ctx.handle);
        }
    }

    fn attach(&self, kind: TargetKind) -> Result<(), SurfaceError> {
        let mut guard = self.lock_active();
        if let Some(ctx) = guard.take() {
            self.api.free_context(ctx.handle);
        }
        let handle = self.api.create_context(kind.as_str())?;
        *guard = Some(ActiveContext { handle, kind });
        Ok(())
    }

    fn lock_active(&self) -> MutexGuard<'_, Option<ActiveContext>> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl VideoRenderBridge for MpvVideoRenderBridge {
    fn render_video(&self, target: VideoRenderTarget) -> Result<bool, SurfaceError> {
        let guard = self.lock_active();
        let Some(ctx) = guard.as_ref() else {
            return Err(SurfaceError::DeviceLost);
        };
        validate_target(ctx.kind, &target)?;
        if !self.api.has_frame(ctx.handle) {
            return Ok(false);
        }
        self.api.render_frame(ctx.handle, &target)
    }
}

impl Drop for MpvVideoRenderBridge {
    fn drop(&mut self) {
        self.reset();
    }
}

fn validate_target(kind: TargetKind, target: &VideoRenderTarget) -> Result<(), SurfaceError> {
    match (kind, target) {
        (TargetKind::OpenGl, VideoRenderTarget::GlFbo { width, height, .. }) => {
            if *width == 0 || *height == 0 {
                return Err(SurfaceError::UploadFailed {
                    message: format!("invalid GL FBO dimensions: {width}x{height}"),
                });
            }
            Ok(())
        }
        (
            TargetKind::Software,
            VideoRenderTarget::SwRgba {
                pixels,
                width,
                height,
                stride,
            },
        ) => {
            if *width == 0 || *height == 0 {
                return Err(SurfaceError::UploadFailed {
                    message: format!("invalid SW RGBA dimensions: {width}x{height}"),
                });
            }
            let min_stride = width.checked_mul(4).ok_or_else(|| SurfaceError::UploadFailed {
                message: "SW RGBA stride overflow".to_string(),
            })?;
            if *stride < min_stride {
                return Err(SurfaceError::UploadFailed {
                    message: format!(
                        "invalid SW RGBA stride {stride} (minimum {min_stride} for width {width})"
                    ),
                });
            }
            let required = (*stride as usize)
                .checked_mul(*height as usize)
                .ok_or_else(|| SurfaceError::UploadFailed {
                    message: "SW RGBA buffer size overflow".to_string(),
                })?;
            if pixels.len() < required {
                return Err(SurfaceError::UploadFailed {
                    message: format!(
                        "SW RGBA buffer too small: {} bytes (need at least {required})",
                        pixels.len()
                    ),
                });
            }
            Ok(())
        }
        (TargetKind::OpenGl, VideoRenderTarget::SwRgba { .. }) => Err(SurfaceError::UploadFailed {
            message: "render target mismatch: OpenGL context cannot render to SwRgba".to_string(),
        }),
        (TargetKind::Software, VideoRenderTarget::GlFbo { .. }) => Err(SurfaceError::UploadFailed {
            message: "render target mismatch: software context cannot render to GlFbo".to_string(),
        }),
    }
}

//! Display output trait boundary, video interop token, and geometry helpers.

use contracts::common::RectU32;
pub use contracts::display::CompositorMode;
use contracts::display::{SurfaceError, ViewportSpec};

/// Opaque handle representing a decoded video surface bound to a display epoch.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct VideoInteropToken {
    handle: u64,
    surface_epoch: u64,
}

impl VideoInteropToken {
    /// Creates a new interop token bound to `surface_epoch`.
    pub const fn new(handle: u64, surface_epoch: u64) -> Self {
        Self {
            handle,
            surface_epoch,
        }
    }

    /// Returns the underlying opaque backend handle.
    pub const fn handle(&self) -> u64 {
        self.handle
    }

    /// Returns the surface epoch this token was created for.
    pub const fn surface_epoch(&self) -> u64 {
        self.surface_epoch
    }

    /// Returns `true` if the token matches `current_epoch`.
    pub const fn is_valid_for_epoch(&self, current_epoch: u64) -> bool {
        self.surface_epoch == current_epoch
    }
}

/// Target surface into which a video render bridge draws a decoded frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VideoRenderTarget {
    /// OpenGL framebuffer object target.
    GlFbo {
        fbo: u32,
        width: u32,
        height: u32,
    },
    /// Software RGBA8 pixel buffer target.
    SwRgba {
        pixels: Vec<u8>,
        width: u32,
        height: u32,
        stride: u32,
    },
}

/// Callback type for resolving OpenGL procedure addresses by symbol name.
pub type GlProcResolver = std::sync::Arc<dyn Fn(&str) -> *const std::ffi::c_void + Send + Sync>;

/// Bridge for rendering decoded video frames into a display target surface.
pub trait VideoRenderBridge: Send + Sync {
    /// Renders the current video frame into `target`, returning `Ok(true)` if a new frame was drawn.
    fn render_video(&self, target: VideoRenderTarget) -> Result<bool, SurfaceError>;
}

/// Output sink boundary for presenting composited frames and tracking surface epochs.
pub trait DisplayOutput: Send + Sync {
    /// Returns the current viewport specification.
    fn viewport(&self) -> ViewportSpec;

    /// Presents a frame for `epoch` in `mode` with the given dirty rectangles and optional video interop token.
    fn present_frame(
        &self,
        epoch: u64,
        mode: CompositorMode,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError>;

    /// Updates the display output to `new_epoch` after a context reset and returns the new viewport.
    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec;
}

/// Validates that `frame_epoch` matches `current_epoch`, returning `SurfaceError::ContextReset` otherwise.
pub fn check_surface_epoch(current_epoch: u64, frame_epoch: u64) -> Result<(), SurfaceError> {
    if current_epoch == frame_epoch {
        Ok(())
    } else {
        Err(SurfaceError::ContextReset {
            new_epoch: current_epoch,
        })
    }
}

/// Returns the smallest bounding rectangle covering both `a` and `b`.
///
/// Empty rectangles (`width == 0 || height == 0`) are ignored. If both are empty,
/// a zero-sized rectangle at `(0, 0)` is returned.
pub fn rect_union(a: RectU32, b: RectU32) -> RectU32 {
    let a_empty = a.width == 0 || a.height == 0;
    let b_empty = b.width == 0 || b.height == 0;
    match (a_empty, b_empty) {
        (true, true) => RectU32 {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        },
        (true, false) => b,
        (false, true) => a,
        (false, false) => {
            let x0 = a.x.min(b.x);
            let y0 = a.y.min(b.y);
            let x1 = a.x.saturating_add(a.width).max(b.x.saturating_add(b.width));
            let y1 = a
                .y
                .saturating_add(a.height)
                .max(b.y.saturating_add(b.height));
            RectU32 {
                x: x0,
                y: y0,
                width: x1.saturating_sub(x0),
                height: y1.saturating_sub(y0),
            }
        }
    }
}

/// Clips `rect` to the bounds of `viewport` using saturating arithmetic.
///
/// If the intersection is empty, the returned rectangle has `width == 0` and `height == 0`.
pub fn rect_clamp_to_viewport(rect: RectU32, viewport: RectU32) -> RectU32 {
    let x0 = rect.x.max(viewport.x);
    let y0 = rect.y.max(viewport.y);
    let x1 = rect
        .x
        .saturating_add(rect.width)
        .min(viewport.x.saturating_add(viewport.width));
    let y1 = rect
        .y
        .saturating_add(rect.height)
        .min(viewport.y.saturating_add(viewport.height));

    if x0 >= x1 || y0 >= y1 {
        return RectU32 {
            x: x0,
            y: y0,
            width: 0,
            height: 0,
        };
    }

    RectU32 {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    }
}

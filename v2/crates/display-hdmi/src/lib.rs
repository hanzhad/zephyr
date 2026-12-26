//! HDMI display output implementation over the `hal-drm-egl` DI port.
//!
//! Law 3: `display-hdmi` depends exclusively on `hal-drm-egl` rather than raw
//! DRM/GBM/EGL bindings.

use std::sync::Arc;

use contracts::common::RectU32;
use contracts::display::{SurfaceError, ViewportSpec};
use display::{check_surface_epoch, rect_clamp_to_viewport, CompositorMode, DisplayOutput, VideoInteropToken};
use hal_drm_egl::DrmDisplayBackend;

/// [`DisplayOutput`] implementation backed by an injected [`DrmDisplayBackend`].
pub struct HdmiDisplayOutput {
    backend: Arc<dyn DrmDisplayBackend>,
}

impl HdmiDisplayOutput {
    /// Constructs an `HdmiDisplayOutput` from an injected [`DrmDisplayBackend`].
    pub fn new(backend: Arc<dyn DrmDisplayBackend>) -> Self {
        Self { backend }
    }
}

impl DisplayOutput for HdmiDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        self.backend.viewport()
    }

    fn present_frame(
        &self,
        epoch: u64,
        _mode: CompositorMode,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        let vp = self.backend.viewport();
        check_surface_epoch(vp.surface_epoch, epoch)?;

        if let Some(token) = interop {
            if !token.is_valid_for_epoch(vp.surface_epoch) {
                return Err(SurfaceError::ContextReset {
                    new_epoch: vp.surface_epoch,
                });
            }
        }

        let bounds = RectU32 {
            x: 0,
            y: 0,
            width: vp.width,
            height: vp.height,
        };
        for &rect in dirty_rects {
            let _clamped = rect_clamp_to_viewport(rect, bounds);
        }

        self.backend.swap_buffers(epoch)
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        let mut vp = self.backend.viewport();
        while vp.surface_epoch < new_epoch {
            let next = self.backend.trigger_hotplug(vp.width, vp.height);
            if next.surface_epoch <= vp.surface_epoch {
                break;
            }
            vp = next;
        }
        vp
    }
}

//! Acceptance tests for `display_hdmi` (`HdmiDisplayOutput` implementing
//! `display::DisplayOutput` over `hal_drm_egl::DrmDisplayBackend`).
//!
//! Law 3: `display-hdmi` must depend on `hal-drm-egl` rather than raw
//! DRM/GBM/EGL bindings.
//!
//! Expected public API of `display_hdmi`:
//!
//! ```rust
//! use std::sync::Arc;
//! use contracts::common::RectU32;
//! use contracts::display::{SurfaceError, ViewportSpec};
//! use display::{DisplayOutput, VideoInteropToken};
//! use hal_drm_egl::DrmDisplayBackend;
//!
//! pub struct HdmiDisplayOutput { /* ... */ }
//!
//! impl HdmiDisplayOutput {
//!     /// Constructs an `HdmiDisplayOutput` from an injected `DrmDisplayBackend`.
//!     pub fn new(backend: Arc<dyn DrmDisplayBackend>) -> Self;
//! }
//!
//! impl DisplayOutput for HdmiDisplayOutput {
//!     fn viewport(&self) -> ViewportSpec;
//!     fn present_frame(
//!         &self,
//!         epoch: u64,
//!         dirty_rects: &[RectU32],
//!         interop: Option<&VideoInteropToken>,
//!     ) -> Result<(), SurfaceError>;
//!     fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec;
//! }
//! ```

use display::CompositorMode;
use std::sync::{Arc, Mutex};

use contracts::common::RectU32;
use contracts::display::{SurfaceError, ViewportSpec};
use display::{DisplayOutput, VideoInteropToken};
use display_hdmi::HdmiDisplayOutput;
use hal_drm_egl::{DrmDisplayBackend, FakeDrmBackend};

fn assert_display_output<T: DisplayOutput + Send + Sync>() {}

struct FailingDrmBackend {
    viewport: Mutex<ViewportSpec>,
    error: SurfaceError,
}

impl FailingDrmBackend {
    fn new(width: u32, height: u32, error: SurfaceError) -> Self {
        Self {
            viewport: Mutex::new(ViewportSpec {
                width,
                height,
                surface_epoch: 1,
            }),
            error,
        }
    }
}

impl DrmDisplayBackend for FailingDrmBackend {
    fn viewport(&self) -> ViewportSpec {
        *self.viewport.lock().expect("viewport lock")
    }

    fn swap_buffers(&self, _expected_epoch: u64) -> Result<(), SurfaceError> {
        Err(self.error.clone())
    }

    fn trigger_hotplug(&self, new_width: u32, new_height: u32) -> ViewportSpec {
        let mut vp = self.viewport.lock().expect("viewport lock");
        vp.width = new_width;
        vp.height = new_height;
        vp.surface_epoch = vp.surface_epoch.saturating_add(1);
        *vp
    }
}

#[test]
fn hdmi_display_output_implements_send_sync_display_output() {
    assert_display_output::<HdmiDisplayOutput>();

    let backend = Arc::new(FakeDrmBackend::new(1920, 1080));
    let output: Arc<dyn DisplayOutput> = Arc::new(HdmiDisplayOutput::new(backend.clone()));

    let vp = output.viewport();
    assert_eq!(
        vp,
        ViewportSpec {
            width: 1920,
            height: 1080,
            surface_epoch: 1,
        }
    );
    assert_eq!(backend.swap_count(), 0);
}

#[test]
fn present_frame_swaps_buffers_and_accepts_empty_clear_and_dirty_rects() {
    let backend = Arc::new(FakeDrmBackend::new(1920, 1080));
    let output = HdmiDisplayOutput::new(backend.clone());
    let epoch = output.viewport().surface_epoch;

    // Clear / full-frame present with empty dirty rect slice.
    assert_eq!(output.present_frame(epoch, CompositorMode::UiOnly, &[], None), Ok(()));
    assert_eq!(backend.swap_count(), 1);

    // Partial damage present with multiple dirty rects including one overlapping edge.
    let dirty = [
        RectU32 {
            x: 16,
            y: 32,
            width: 320,
            height: 180,
        },
        RectU32 {
            x: 1800,
            y: 1000,
            width: 400,
            height: 200,
        },
    ];
    assert_eq!(output.present_frame(epoch, CompositorMode::UiOnly, &dirty, None), Ok(()));
    assert_eq!(backend.swap_count(), 2);

    // Present with a valid video interop token for the current epoch.
    let token = VideoInteropToken::new(0x1234_5678, epoch);
    assert_eq!(output.present_frame(epoch, CompositorMode::UiOnly, &dirty, Some(&token)), Ok(()));
    assert_eq!(backend.swap_count(), 3);
}

#[test]
fn viewport_reflects_backend_dimensions_and_hotplug_updates() {
    let backend = Arc::new(FakeDrmBackend::new(1280, 720));
    let output = HdmiDisplayOutput::new(backend.clone());

    assert_eq!(
        output.viewport(),
        ViewportSpec {
            width: 1280,
            height: 720,
            surface_epoch: 1,
        }
    );

    let hotplugged = backend.trigger_hotplug(3840, 2160);
    assert_eq!(output.viewport(), hotplugged);
    assert_eq!(output.viewport().width, 3840);
    assert_eq!(output.viewport().height, 2160);
    assert!(output.viewport().surface_epoch > 1);
}

#[test]
fn present_frame_rejects_stale_epoch_after_hotplug_with_context_reset() {
    let backend = Arc::new(FakeDrmBackend::new(1920, 1080));
    let output = HdmiDisplayOutput::new(backend.clone());
    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    }];

    assert_eq!(output.present_frame(1, CompositorMode::UiOnly, &dirty, None), Ok(()));
    assert_eq!(backend.swap_count(), 1);

    let updated = backend.trigger_hotplug(1280, 720);
    let err = output
        .present_frame(1, CompositorMode::UiOnly, &dirty, None)
        .expect_err("stale epoch after hotplug must return ContextReset");
    assert_eq!(
        err,
        SurfaceError::ContextReset {
            new_epoch: updated.surface_epoch,
        }
    );
    assert_eq!(
        backend.swap_count(),
        1,
        "failed present_frame must not increment swap_count"
    );

    assert_eq!(
        output.present_frame(updated.surface_epoch, CompositorMode::UiOnly, &dirty, None),
        Ok(())
    );
    assert_eq!(backend.swap_count(), 2);
}

#[test]
fn present_frame_rejects_stale_interop_token_without_swapping() {
    let backend = Arc::new(FakeDrmBackend::new(1920, 1080));
    let output = HdmiDisplayOutput::new(backend.clone());
    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 640,
        height: 360,
    }];

    let stale_token = VideoInteropToken::new(0xDEAD_BEEF, 1);
    assert_eq!(output.present_frame(1, CompositorMode::UiOnly, &dirty, Some(&stale_token)), Ok(()));
    assert_eq!(backend.swap_count(), 1);

    let updated = backend.trigger_hotplug(1920, 1080);
    let err = output
        .present_frame(updated.surface_epoch, CompositorMode::UiOnly, &dirty, Some(&stale_token))
        .expect_err("stale interop token must fail with ContextReset");
    assert_eq!(
        err,
        SurfaceError::ContextReset {
            new_epoch: updated.surface_epoch,
        }
    );
    assert_eq!(
        backend.swap_count(),
        1,
        "stale interop token must fail before swapping buffers"
    );

    let fresh_token = VideoInteropToken::new(0xCAFE_BABE, updated.surface_epoch);
    assert_eq!(
        output.present_frame(updated.surface_epoch, CompositorMode::UiOnly, &dirty, Some(&fresh_token)),
        Ok(())
    );
    assert_eq!(backend.swap_count(), 2);
}

#[test]
fn handle_context_reset_advances_epoch_and_rejects_previous_epoch() {
    let backend = Arc::new(FakeDrmBackend::new(1920, 1080));
    let output = HdmiDisplayOutput::new(backend.clone());
    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    }];

    let reset_vp = output.handle_context_reset(2);
    assert_eq!(reset_vp.width, 1920);
    assert_eq!(reset_vp.height, 1080);
    assert_eq!(reset_vp.surface_epoch, 2);
    assert_eq!(output.viewport(), reset_vp);

    assert_eq!(
        output.present_frame(1, CompositorMode::UiOnly, &dirty, None),
        Err(SurfaceError::ContextReset { new_epoch: 2 })
    );
    assert_eq!(backend.swap_count(), 0);

    assert_eq!(output.present_frame(2, CompositorMode::UiOnly, &dirty, None), Ok(()));
    assert_eq!(backend.swap_count(), 1);
}

#[test]
fn present_frame_propagates_backend_errors() {
    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 1280,
        height: 720,
    }];

    let device_lost_backend = Arc::new(FailingDrmBackend::new(1280, 720, SurfaceError::DeviceLost));
    let output = HdmiDisplayOutput::new(device_lost_backend);
    assert_eq!(
        output.present_frame(1, CompositorMode::UiOnly, &dirty, None),
        Err(SurfaceError::DeviceLost)
    );

    let upload_err = SurfaceError::UploadFailed {
        message: "eglSwapBuffers failed".to_string(),
    };
    let upload_backend = Arc::new(FailingDrmBackend::new(1280, 720, upload_err.clone()));
    let output = HdmiDisplayOutput::new(upload_backend);
    assert_eq!(output.present_frame(1, CompositorMode::UiOnly, &dirty, None), Err(upload_err));

    let reset_err = SurfaceError::ContextReset { new_epoch: 9 };
    let reset_backend = Arc::new(FailingDrmBackend::new(1280, 720, reset_err.clone()));
    let output = HdmiDisplayOutput::new(reset_backend);
    assert_eq!(output.present_frame(1, CompositorMode::UiOnly, &dirty, None), Err(reset_err));
}


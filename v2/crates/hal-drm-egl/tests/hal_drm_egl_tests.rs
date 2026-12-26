//! Acceptance tests for `hal_drm_egl` typed DRM/GBM/EGL surface wrapper port
//! and fake backend (Law 3: sole crate permitted to wrap DRM/GBM/EGL/raw GL).
//!
//! Expected public API of `hal_drm_egl`:
//!
//! ```rust
//! use contracts::display::{SurfaceError, ViewportSpec};
//!
//! pub trait DrmDisplayBackend: Send + Sync {
//!     fn viewport(&self) -> ViewportSpec;
//!     fn swap_buffers(&self, expected_epoch: u64) -> Result<(), SurfaceError>;
//!     fn trigger_hotplug(&self, new_width: u32, new_height: u32) -> ViewportSpec;
//! }
//!
//! pub struct FakeDrmBackend { /* ... */ }
//!
//! impl FakeDrmBackend {
//!     /// Creates a fake DRM display backend initialized at `surface_epoch = 1`.
//!     pub fn new(width: u32, height: u32) -> Self;
//!     /// Number of successful `swap_buffers` calls recorded.
//!     pub fn swap_count(&self) -> u64;
//! }
//! ```

use std::sync::Arc;

use contracts::display::{SurfaceError, ViewportSpec};
use hal_drm_egl::{DrmDisplayBackend, FakeDrmBackend};

fn assert_drm_backend<T: DrmDisplayBackend + Send + Sync>() {}

#[test]
fn fake_drm_backend_satisfies_send_sync_and_object_safe_port() {
    assert_drm_backend::<FakeDrmBackend>();

    let backend: Arc<dyn DrmDisplayBackend> = Arc::new(FakeDrmBackend::new(1920, 1080));
    let vp = backend.viewport();
    assert_eq!(vp.width, 1920);
    assert_eq!(vp.height, 1080);
    assert_eq!(backend.swap_buffers(vp.surface_epoch), Ok(()));
}

#[test]
fn initial_viewport_reports_dimensions_and_epoch_one() {
    let backend = FakeDrmBackend::new(1280, 720);
    assert_eq!(
        backend.viewport(),
        ViewportSpec {
            width: 1280,
            height: 720,
            surface_epoch: 1,
        }
    );
    assert_eq!(backend.swap_count(), 0);
}

#[test]
fn swap_buffers_succeeds_for_current_epoch_and_tracks_count() {
    let backend = FakeDrmBackend::new(1920, 1080);
    let epoch = backend.viewport().surface_epoch;

    assert_eq!(backend.swap_buffers(epoch), Ok(()));
    assert_eq!(backend.swap_buffers(epoch), Ok(()));
    assert_eq!(backend.swap_count(), 2);
}

#[test]
fn hotplug_advances_epoch_updates_viewport_and_resets_stale_swaps() {
    let backend = FakeDrmBackend::new(1920, 1080);
    let initial_epoch = backend.viewport().surface_epoch;
    assert_eq!(backend.swap_buffers(initial_epoch), Ok(()));
    assert_eq!(backend.swap_count(), 1);

    let updated = backend.trigger_hotplug(1280, 720);
    assert_eq!(updated.width, 1280);
    assert_eq!(updated.height, 720);
    assert!(
        updated.surface_epoch > initial_epoch,
        "hotplug must strictly advance surface_epoch (was {initial_epoch}, got {})",
        updated.surface_epoch
    );
    assert_eq!(backend.viewport(), updated);

    let err = backend
        .swap_buffers(initial_epoch)
        .expect_err("swap_buffers with stale epoch must return ContextReset");
    assert_eq!(
        err,
        SurfaceError::ContextReset {
            new_epoch: updated.surface_epoch,
        }
    );
    assert_eq!(
        backend.swap_count(),
        1,
        "failed swap_buffers must not increment swap_count"
    );

    assert_eq!(backend.swap_buffers(updated.surface_epoch), Ok(()));
    assert_eq!(backend.swap_count(), 2);
}

#[test]
fn multiple_hotplugs_strictly_advance_surface_epoch() {
    let backend = FakeDrmBackend::new(1920, 1080);
    let e1 = backend.viewport().surface_epoch;

    let vp2 = backend.trigger_hotplug(3840, 2160);
    let vp3 = backend.trigger_hotplug(1280, 720);

    assert!(vp2.surface_epoch > e1);
    assert!(vp3.surface_epoch > vp2.surface_epoch);
    assert_eq!(vp3.width, 1280);
    assert_eq!(vp3.height, 720);
    assert_eq!(backend.viewport(), vp3);

    assert_eq!(
        backend.swap_buffers(e1),
        Err(SurfaceError::ContextReset {
            new_epoch: vp3.surface_epoch,
        })
    );
    assert_eq!(
        backend.swap_buffers(vp2.surface_epoch),
        Err(SurfaceError::ContextReset {
            new_epoch: vp3.surface_epoch,
        })
    );
    assert_eq!(backend.swap_buffers(vp3.surface_epoch), Ok(()));
    assert_eq!(backend.swap_count(), 1);
}

#[test]
fn swap_buffers_rejects_mismatched_future_epoch_with_context_reset() {
    let backend = FakeDrmBackend::new(1920, 1080);
    let current = backend.viewport().surface_epoch;

    assert_eq!(
        backend.swap_buffers(current + 1),
        Err(SurfaceError::ContextReset { new_epoch: current })
    );
    assert_eq!(backend.swap_count(), 0);
}

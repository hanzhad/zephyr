//! Acceptance tests for Phase 2B `hal_drm_egl` pure-`std` Linux DRM/sysfs backend.
//!
//! Expected public API additions to `hal_drm_egl`:
//!
//! ```rust
//! use std::path::PathBuf;
//! use contracts::display::{SurfaceError, ViewportSpec};
//! use crate::DrmDisplayBackend;
//!
//! /// Pure-`std` Linux DRM/sysfs display backend implementing [`DrmDisplayBackend`].
//! pub struct LinuxDrmBackend { /* ... */ }
//!
//! impl LinuxDrmBackend {
//!     /// Creates a Linux DRM backend pointing at `card_path` and probing connectors
//!     /// under `sysfs_drm_root` (e.g. `/sys/class/drm`).
//!     ///
//!     /// When `sysfs_drm_root` or a connector directory is missing, the backend
//!     /// reports disconnected status cleanly without panicking.
//!     pub fn new(card_path: impl Into<PathBuf>, sysfs_drm_root: impl Into<PathBuf>) -> Self;
//!
//!     /// Returns `true` when a probed DRM connector reports `status == "connected"`.
//!     pub fn is_connected(&self) -> bool;
//!
//!     /// Returns parsed `(width, height)` display modes from the connector's `modes` file.
//!     pub fn modes(&self) -> Vec<(u32, u32)>;
//!
//!     /// Number of successful `swap_buffers` frame presentations recorded.
//!     pub fn swap_count(&self) -> u64;
//! }
//!
//! impl DrmDisplayBackend for LinuxDrmBackend {
//!     fn viewport(&self) -> ViewportSpec;
//!     fn swap_buffers(&self, expected_epoch: u64) -> Result<(), SurfaceError>;
//!     fn trigger_hotplug(&self, new_width: u32, new_height: u32) -> ViewportSpec;
//! }
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use contracts::display::{SurfaceError, ViewportSpec};
use hal_drm_egl::{DrmDisplayBackend, LinuxDrmBackend};

fn assert_drm_backend<T: DrmDisplayBackend + Send + Sync>() {}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock before unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "zephyr-hal-drm-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("failed to create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_connector(sysfs_root: &Path, name: &str, status: &str, modes: &str) {
    let dir = sysfs_root.join(name);
    fs::create_dir_all(&dir).expect("failed to create connector dir");
    fs::write(dir.join("status"), status).expect("failed to write status");
    fs::write(dir.join("modes"), modes).expect("failed to write modes");
}

#[test]
fn linux_drm_backend_satisfies_send_sync_and_object_safe_port() {
    assert_drm_backend::<LinuxDrmBackend>();

    let sysfs = TempDir::new("trait-object");
    write_connector(sysfs.path(), "card0-HDMI-A-1", "connected\n", "1920x1080\n");

    let backend: Arc<dyn DrmDisplayBackend> =
        Arc::new(LinuxDrmBackend::new("/dev/dri/card0", sysfs.path()));
    let vp = backend.viewport();
    assert_eq!(vp.width, 1920);
    assert_eq!(vp.height, 1080);
    assert_eq!(backend.swap_buffers(vp.surface_epoch), Ok(()));
}

#[test]
fn sysfs_probe_reads_connected_status_and_parses_modes() {
    let sysfs = TempDir::new("connected");
    write_connector(
        sysfs.path(),
        "card0-HDMI-A-1",
        "connected\n",
        "1920x1080\n1280x720\n",
    );

    let backend = LinuxDrmBackend::new("/dev/dri/card0", sysfs.path());

    assert!(backend.is_connected());
    assert_eq!(backend.modes(), vec![(1920, 1080), (1280, 720)]);
    assert_eq!(
        backend.viewport(),
        ViewportSpec {
            width: 1920,
            height: 1080,
            surface_epoch: 1,
        }
    );
}

#[test]
fn sysfs_probe_reads_disconnected_status() {
    let sysfs = TempDir::new("disconnected");
    write_connector(
        sysfs.path(),
        "card0-HDMI-A-1",
        "disconnected\n",
        "1920x1080\n",
    );

    let backend = LinuxDrmBackend::new("/dev/dri/card0", sysfs.path());

    assert!(!backend.is_connected());
    assert!(backend.modes().is_empty());
}

#[test]
fn missing_sysfs_root_returns_disconnected_without_panicking() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before unix epoch")
        .as_nanos();
    let missing = std::env::temp_dir().join(format!(
        "zephyr-hal-drm-missing-{}-{nanos}",
        std::process::id()
    ));
    assert!(!missing.exists(), "expected sysfs root to not exist");

    let backend = LinuxDrmBackend::new("/dev/dri/card0", &missing);

    assert!(!backend.is_connected());
    assert!(backend.modes().is_empty());
}

#[test]
fn empty_sysfs_root_without_connector_returns_disconnected_without_panicking() {
    let sysfs = TempDir::new("empty");

    let backend = LinuxDrmBackend::new("/dev/dri/card0", sysfs.path());

    assert!(!backend.is_connected());
    assert!(backend.modes().is_empty());
}

#[test]
fn swap_buffers_increments_swap_count_and_rejects_stale_epoch() {
    let sysfs = TempDir::new("swap-count");
    write_connector(sysfs.path(), "card0-HDMI-A-1", "connected\n", "1920x1080\n");

    let backend = LinuxDrmBackend::new("/dev/dri/card0", sysfs.path());
    let epoch = backend.viewport().surface_epoch;
    assert_eq!(backend.swap_count(), 0);

    assert_eq!(backend.swap_buffers(epoch), Ok(()));
    assert_eq!(backend.swap_buffers(epoch), Ok(()));
    assert_eq!(backend.swap_count(), 2);

    assert_eq!(
        backend.swap_buffers(epoch + 1),
        Err(SurfaceError::ContextReset { new_epoch: epoch })
    );
    assert_eq!(
        backend.swap_count(),
        2,
        "failed swap_buffers must not increment swap_count"
    );
}

#[test]
fn trigger_hotplug_updates_viewport_and_advances_epoch() {
    let sysfs = TempDir::new("hotplug");
    write_connector(sysfs.path(), "card0-HDMI-A-1", "connected\n", "1920x1080\n");

    let backend = LinuxDrmBackend::new("/dev/dri/card0", sysfs.path());
    let initial_epoch = backend.viewport().surface_epoch;
    assert_eq!(backend.swap_buffers(initial_epoch), Ok(()));
    assert_eq!(backend.swap_count(), 1);

    let updated = backend.trigger_hotplug(1280, 720);
    assert_eq!(updated.width, 1280);
    assert_eq!(updated.height, 720);
    assert!(updated.surface_epoch > initial_epoch);
    assert_eq!(backend.viewport(), updated);

    assert_eq!(
        backend.swap_buffers(initial_epoch),
        Err(SurfaceError::ContextReset {
            new_epoch: updated.surface_epoch,
        })
    );
    assert_eq!(backend.swap_count(), 1);

    assert_eq!(backend.swap_buffers(updated.surface_epoch), Ok(()));
    assert_eq!(backend.swap_count(), 2);
}

//! Pure-`std` Linux DRM/sysfs display backend.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use contracts::display::{SurfaceError, ViewportSpec};

use crate::{lock_unpoisoned, DrmDisplayBackend};

#[derive(Debug)]
struct LinuxDrmState {
    viewport: ViewportSpec,
    swap_count: u64,
    connected: bool,
    modes: Vec<(u32, u32)>,
}

/// Pure-`std` Linux DRM/sysfs display backend implementing [`DrmDisplayBackend`].
#[derive(Debug)]
pub struct LinuxDrmBackend {
    state: Mutex<LinuxDrmState>,
}

impl LinuxDrmBackend {
    /// Creates a Linux DRM backend pointing at `card_path` and probing connectors
    /// under `sysfs_drm_root` (e.g. `/sys/class/drm`).
    ///
    /// When `sysfs_drm_root` or a connector directory is missing, the backend
    /// reports disconnected status cleanly without panicking.
    pub fn new(card_path: impl Into<PathBuf>, sysfs_drm_root: impl Into<PathBuf>) -> Self {
        let card_path = card_path.into();
        let sysfs_drm_root = sysfs_drm_root.into();
        let (connected, modes) = probe_connectors(&card_path, &sysfs_drm_root);
        let (width, height) = modes.first().copied().unwrap_or((0, 0));

        Self {
            state: Mutex::new(LinuxDrmState {
                viewport: ViewportSpec {
                    width,
                    height,
                    surface_epoch: 1,
                },
                swap_count: 0,
                connected,
                modes,
            }),
        }
    }

    /// Returns `true` when a probed DRM connector reports `status == "connected"`.
    pub fn is_connected(&self) -> bool {
        lock_unpoisoned(&self.state).connected
    }

    /// Returns parsed `(width, height)` display modes from the connector's `modes` file.
    pub fn modes(&self) -> Vec<(u32, u32)> {
        lock_unpoisoned(&self.state).modes.clone()
    }

    /// Number of successful `swap_buffers` frame presentations recorded.
    pub fn swap_count(&self) -> u64 {
        lock_unpoisoned(&self.state).swap_count
    }
}

impl DrmDisplayBackend for LinuxDrmBackend {
    fn viewport(&self) -> ViewportSpec {
        lock_unpoisoned(&self.state).viewport
    }

    fn swap_buffers(&self, expected_epoch: u64) -> Result<(), SurfaceError> {
        let mut state = lock_unpoisoned(&self.state);
        if expected_epoch != state.viewport.surface_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: state.viewport.surface_epoch,
            });
        }
        state.swap_count = state.swap_count.saturating_add(1);
        Ok(())
    }

    fn trigger_hotplug(&self, new_width: u32, new_height: u32) -> ViewportSpec {
        let mut state = lock_unpoisoned(&self.state);
        let next_epoch = state
            .viewport
            .surface_epoch
            .checked_add(1)
            .expect("surface_epoch overflow");
        state.viewport = ViewportSpec {
            width: new_width,
            height: new_height,
            surface_epoch: next_epoch,
        };
        state.viewport
    }
}

fn probe_connectors(card_path: &Path, sysfs_drm_root: &Path) -> (bool, Vec<(u32, u32)>) {
    let Some(card_name) = card_path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
    else {
        return (false, Vec::new());
    };
    let prefix = format!("{card_name}-");

    let entries = match fs::read_dir(sysfs_drm_root) {
        Ok(entries) => entries,
        Err(_) => return (false, Vec::new()),
    };

    let mut connectors: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .map(|entry| entry.path())
        .collect();

    connectors.sort();

    for connector_dir in connectors {
        let status = match fs::read_to_string(connector_dir.join("status")) {
            Ok(text) => text,
            Err(_) => continue,
        };
        if status.trim() == "connected" {
            let modes = match fs::read_to_string(connector_dir.join("modes")) {
                Ok(text) => parse_modes(&text),
                Err(_) => Vec::new(),
            };
            return (true, modes);
        }
    }

    (false, Vec::new())
}

fn parse_modes(contents: &str) -> Vec<(u32, u32)> {
    contents
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            let (w_str, h_str) = trimmed.split_once('x')?;
            let width = w_str.parse::<u32>().ok()?;
            let height = h_str.parse::<u32>().ok()?;
            if width == 0 || height == 0 {
                return None;
            }
            Some((width, height))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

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
                "hal-drm-unit-{label}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("failed to create temp dir");
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn missing_card_file_name_returns_disconnected() {
        let sysfs = TempDir::new("missing-card-name");
        let connector = sysfs.path.join("card1-HDMI-A-1");
        fs::create_dir_all(&connector).expect("failed to create connector dir");
        fs::write(connector.join("status"), "connected\n").expect("failed to write status");
        fs::write(connector.join("modes"), "1920x1080\n").expect("failed to write modes");

        for invalid_card in ["", "/"] {
            let backend = LinuxDrmBackend::new(invalid_card, &sysfs.path);
            assert!(
                !backend.is_connected(),
                "expected disconnected for card_path={invalid_card:?}"
            );
            assert!(
                backend.modes().is_empty(),
                "expected empty modes for card_path={invalid_card:?}"
            );
        }
    }
}

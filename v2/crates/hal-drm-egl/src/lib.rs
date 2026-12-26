//! Typed DRM/GBM/EGL display backend port, deterministic fake backend, and
//! pure-`std` Linux DRM/sysfs and framebuffer scanout backends.
//!
//! Law 3: `hal-drm-egl` is the sole crate permitted to wrap DRM, GBM, EGL,
//! or raw GL bindings.

use std::sync::{Mutex, MutexGuard};

use contracts::display::{SurfaceError, ViewportSpec};

mod drm_gbm_egl;
mod fb;
mod gles;
mod linux;

pub use drm_gbm_egl::{
    make_gl_proc_resolver, DrmGbmEglApi, DrmGbmEglBackend, GlProcResolver, PageFlipTracker,
    RuntimeDrmGbmEglApi, LIBDRM_SONAME, LIBEGL_SONAME, LIBGBM_SONAME,
};
pub use fb::{DrmError, LinuxFbScanout};
pub use gles::{
    linear_gradient_shader, rect_sdf_shader, shadow_quad_shader, textured_quad_shader, GlesApi,
    GlesRenderer, ShaderProgramSource, GL_ALPHA, GL_RGBA, GL_SCISSOR_TEST, GL_UNPACK_ALIGNMENT,
    LIBGLESV2_SONAME,
};
pub use linux::LinuxDrmBackend;

/// Object-safe boundary for DRM/GBM/EGL display presentation and hotplug events.
pub trait DrmDisplayBackend: Send + Sync {
    /// Returns the currently active viewport dimensions and surface epoch.
    fn viewport(&self) -> ViewportSpec;

    /// Presents the current frame if `expected_epoch` matches the active surface epoch.
    ///
    /// Returns [`SurfaceError::ContextReset`] carrying the current epoch when
    /// `expected_epoch` does not match.
    fn swap_buffers(&self, expected_epoch: u64) -> Result<(), SurfaceError>;

    /// Simulates or applies a display hotplug event, advancing the surface epoch
    /// and updating the active viewport dimensions.
    fn trigger_hotplug(&self, new_width: u32, new_height: u32) -> ViewportSpec;
}

#[derive(Debug)]
struct FakeDrmState {
    viewport: ViewportSpec,
    swap_count: u64,
}

/// Deterministic in-memory [`DrmDisplayBackend`] for unit and integration tests.
#[derive(Debug)]
pub struct FakeDrmBackend {
    state: Mutex<FakeDrmState>,
}

impl FakeDrmBackend {
    /// Creates a fake DRM display backend initialized at `surface_epoch = 1`.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            state: Mutex::new(FakeDrmState {
                viewport: ViewportSpec {
                    width,
                    height,
                    surface_epoch: 1,
                },
                swap_count: 0,
            }),
        }
    }

    /// Number of successful `swap_buffers` calls recorded.
    pub fn swap_count(&self) -> u64 {
        lock_unpoisoned(&self.state).swap_count
    }
}

impl DrmDisplayBackend for FakeDrmBackend {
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

pub(crate) fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

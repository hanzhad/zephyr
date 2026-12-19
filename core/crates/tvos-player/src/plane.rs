use std::ffi::{CString, c_char, c_int};
use std::sync::Mutex;

use thiserror::Error;

unsafe extern "C" {
    fn tvos_drm_open(device_path: *const c_char) -> c_int;
    fn tvos_drm_probe_planes(
        fd: c_int,
        out_plane_count: *mut u32,
        out_first_plane_id: *mut u32,
        out_first_crtc_id: *mut u32,
    ) -> c_int;
    fn tvos_drm_set_plane(
        fd: c_int,
        plane_id: u32,
        crtc_id: u32,
        fb_id: u32,
        crtc_x: i32,
        crtc_y: i32,
        crtc_w: u32,
        crtc_h: u32,
        src_w: u32,
        src_h: u32,
    ) -> c_int;
    fn tvos_drm_disable_plane(fd: c_int, plane_id: u32, crtc_id: u32) -> c_int;
    fn tvos_drm_close(fd: c_int);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PipGeometry {
    /// Bottom-right 1080p PiP window with 32 px margin: `1920 - 480 - 32 = 1408`, `1080 - 270 - 32 = 778`.
    pub const DEFAULT_1080P: Self = Self {
        x: 1408,
        y: 778,
        width: 480,
        height: 270,
    };

    pub const FULLSCREEN_1080P: Self = Self {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
}

impl Default for PipGeometry {
    fn default() -> Self {
        Self::DEFAULT_1080P
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaneMode {
    Hidden,
    Fullscreen,
    Pip(PipGeometry),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlaneError {
    #[error("failed to open DRM device '{path}': errno {errno}")]
    OpenFailed { path: String, errno: i32 },
    #[error("DRM plane probe failed: errno {0}")]
    ProbeFailed(i32),
    #[error("DRM plane operation failed: errno {0}")]
    OperationFailed(i32),
    #[error("invalid DRM geometry: width={width}, height={height}")]
    InvalidGeometry { width: u32, height: u32 },
}

pub trait DrmVideoPlane: Send + Sync {
    fn set_fullscreen(&self) -> Result<(), PlaneError>;
    fn set_pip(&self, geometry: PipGeometry) -> Result<(), PlaneError>;
    fn hide(&self) -> Result<(), PlaneError>;
    fn state(&self) -> PlaneMode;

    /// Returns `true` whenever fullscreen or PiP video is active on the hardware plane,
    /// preventing allocation of a second hardware H.264 decoder (Pi 3B+ single-decoder limit).
    fn single_decoder_poster_only(&self) -> bool {
        matches!(self.state(), PlaneMode::Fullscreen | PlaneMode::Pip(_))
    }
}

#[derive(Debug, Default)]
pub struct HeadlessPlaneBackend {
    inner: Mutex<HeadlessPlaneState>,
}

#[derive(Debug)]
struct HeadlessPlaneState {
    mode: PlaneMode,
    history: Vec<PlaneMode>,
}

impl Default for HeadlessPlaneState {
    fn default() -> Self {
        Self {
            mode: PlaneMode::Hidden,
            history: vec![PlaneMode::Hidden],
        }
    }
}

impl HeadlessPlaneBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn history(&self) -> Vec<PlaneMode> {
        self.inner
            .lock()
            .expect("headless plane mutex poisoned")
            .history
            .clone()
    }
}

impl DrmVideoPlane for HeadlessPlaneBackend {
    fn set_fullscreen(&self) -> Result<(), PlaneError> {
        let mut guard = self.inner.lock().expect("headless plane mutex poisoned");
        guard.mode = PlaneMode::Fullscreen;
        guard.history.push(PlaneMode::Fullscreen);
        Ok(())
    }

    fn set_pip(&self, geometry: PipGeometry) -> Result<(), PlaneError> {
        if geometry.width == 0 || geometry.height == 0 {
            return Err(PlaneError::InvalidGeometry {
                width: geometry.width,
                height: geometry.height,
            });
        }
        let mut guard = self.inner.lock().expect("headless plane mutex poisoned");
        let next = PlaneMode::Pip(geometry);
        guard.mode = next;
        guard.history.push(next);
        Ok(())
    }

    fn hide(&self) -> Result<(), PlaneError> {
        let mut guard = self.inner.lock().expect("headless plane mutex poisoned");
        guard.mode = PlaneMode::Hidden;
        guard.history.push(PlaneMode::Hidden);
        Ok(())
    }

    fn state(&self) -> PlaneMode {
        self.inner
            .lock()
            .expect("headless plane mutex poisoned")
            .mode
    }
}

#[derive(Debug)]
pub struct KmsPlaneBackend {
    fd: c_int,
    plane_id: u32,
    crtc_id: u32,
    fb_id: u32,
    plane_count: u32,
    mode: Mutex<PlaneMode>,
}

impl KmsPlaneBackend {
    pub fn open(device_path: &str, fb_id: u32) -> Result<Self, PlaneError> {
        let cpath = CString::new(device_path).map_err(|_| PlaneError::OpenFailed {
            path: device_path.to_owned(),
            errno: 22,
        })?;
        let fd = unsafe { tvos_drm_open(cpath.as_ptr()) };
        if fd < 0 {
            return Err(PlaneError::OpenFailed {
                path: device_path.to_owned(),
                errno: -fd,
            });
        }

        let mut plane_count: u32 = 0;
        let mut plane_id: u32 = 0;
        let mut crtc_id: u32 = 0;
        let rc = unsafe {
            tvos_drm_probe_planes(fd, &mut plane_count, &mut plane_id, &mut crtc_id)
        };
        if rc < 0 {
            unsafe { tvos_drm_close(fd) };
            return Err(PlaneError::ProbeFailed(-rc));
        }

        Ok(Self {
            fd,
            plane_id,
            crtc_id,
            fb_id,
            plane_count,
            mode: Mutex::new(PlaneMode::Hidden),
        })
    }

    pub const fn plane_count(&self) -> u32 {
        self.plane_count
    }

    pub const fn plane_id(&self) -> u32 {
        self.plane_id
    }

    pub const fn crtc_id(&self) -> u32 {
        self.crtc_id
    }
}

impl DrmVideoPlane for KmsPlaneBackend {
    fn set_fullscreen(&self) -> Result<(), PlaneError> {
        let g = PipGeometry::FULLSCREEN_1080P;
        let rc = unsafe {
            tvos_drm_set_plane(
                self.fd,
                self.plane_id,
                self.crtc_id,
                self.fb_id,
                g.x,
                g.y,
                g.width,
                g.height,
                g.width,
                g.height,
            )
        };
        if rc < 0 {
            return Err(PlaneError::OperationFailed(-rc));
        }
        *self.mode.lock().expect("kms plane mutex poisoned") = PlaneMode::Fullscreen;
        Ok(())
    }

    fn set_pip(&self, geometry: PipGeometry) -> Result<(), PlaneError> {
        if geometry.width == 0 || geometry.height == 0 {
            return Err(PlaneError::InvalidGeometry {
                width: geometry.width,
                height: geometry.height,
            });
        }
        let rc = unsafe {
            tvos_drm_set_plane(
                self.fd,
                self.plane_id,
                self.crtc_id,
                self.fb_id,
                geometry.x,
                geometry.y,
                geometry.width,
                geometry.height,
                PipGeometry::FULLSCREEN_1080P.width,
                PipGeometry::FULLSCREEN_1080P.height,
            )
        };
        if rc < 0 {
            return Err(PlaneError::OperationFailed(-rc));
        }
        *self.mode.lock().expect("kms plane mutex poisoned") = PlaneMode::Pip(geometry);
        Ok(())
    }

    fn hide(&self) -> Result<(), PlaneError> {
        let rc = unsafe { tvos_drm_disable_plane(self.fd, self.plane_id, self.crtc_id) };
        if rc < 0 {
            return Err(PlaneError::OperationFailed(-rc));
        }
        *self.mode.lock().expect("kms plane mutex poisoned") = PlaneMode::Hidden;
        Ok(())
    }

    fn state(&self) -> PlaneMode {
        *self.mode.lock().expect("kms plane mutex poisoned")
    }
}

impl Drop for KmsPlaneBackend {
    fn drop(&mut self) {
        if self.fd >= 0 {
            unsafe { tvos_drm_close(self.fd) };
            self.fd = -1;
        }
    }
}

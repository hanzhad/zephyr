//! Regression tests for PR #133 auto-review fixes on `hal-drm-egl`:
//! - RAII release of DRM fd, GBM device, and EGL display on `Drop` and on every
//!   `DrmGbmEglBackend::new` error path (in reverse acquisition order).
//! - Distinct `DrmError::Unsupported` variant surfaced by `page_flip` when no
//!   EGL surface is bound.

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use hal_drm_egl::{DrmError, DrmGbmEglApi, DrmGbmEglBackend};

#[derive(Default)]
struct CountingState {
    events: Vec<String>,
    open_drm_count: usize,
    close_drm_count: usize,
    create_gbm_count: usize,
    destroy_gbm_count: usize,
    init_egl_count: usize,
    terminate_egl_count: usize,
    fail_create_gbm: bool,
    fail_init_egl: bool,
}

struct CountingFakeApi {
    state: Mutex<CountingState>,
}

impl CountingFakeApi {
    fn new(fail_create_gbm: bool, fail_init_egl: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(CountingState {
                fail_create_gbm,
                fail_init_egl,
                ..CountingState::default()
            }),
        })
    }

    fn snapshot(&self) -> (Vec<String>, (usize, usize), (usize, usize), (usize, usize)) {
        let s = self.state.lock().expect("lock counting fake");
        (
            s.events.clone(),
            (s.open_drm_count, s.close_drm_count),
            (s.create_gbm_count, s.destroy_gbm_count),
            (s.init_egl_count, s.terminate_egl_count),
        )
    }
}

impl DrmGbmEglApi for CountingFakeApi {
    fn open_drm(&self, card_path: &str) -> Result<u64, DrmError> {
        let mut s = self.state.lock().expect("lock counting fake");
        s.open_drm_count += 1;
        s.events.push(format!("open_drm:{card_path}"));
        Ok(11)
    }

    fn create_gbm_device(&self, drm_fd: u64) -> Result<u64, DrmError> {
        let mut s = self.state.lock().expect("lock counting fake");
        if s.fail_create_gbm {
            s.events.push(format!("create_gbm_device_err:{drm_fd}"));
            return Err(DrmError::InvalidGeometry("simulated gbm failure".into()));
        }
        s.create_gbm_count += 1;
        s.events.push(format!("create_gbm_device:{drm_fd}"));
        Ok(22)
    }

    fn init_egl(&self, gbm_device: u64) -> Result<u64, DrmError> {
        let mut s = self.state.lock().expect("lock counting fake");
        if s.fail_init_egl {
            s.events.push(format!("init_egl_err:{gbm_device}"));
            return Err(DrmError::InvalidGeometry("simulated egl init failure".into()));
        }
        s.init_egl_count += 1;
        s.events.push(format!("init_egl:{gbm_device}"));
        Ok(33)
    }

    fn page_flip(&self, _egl_handle: u64, _width: u32, _height: u32) -> Result<(), DrmError> {
        Err(DrmError::Unsupported(
            "surface not bound in R6a test fake".into(),
        ))
    }

    fn get_proc_address(&self, _symbol: &str) -> *const c_void {
        std::ptr::null()
    }

    fn close_drm(&self, drm_fd: u64) {
        let mut s = self.state.lock().expect("lock counting fake");
        s.close_drm_count += 1;
        s.events.push(format!("close_drm:{drm_fd}"));
    }

    fn destroy_gbm_device(&self, gbm_device: u64) {
        let mut s = self.state.lock().expect("lock counting fake");
        s.destroy_gbm_count += 1;
        s.events.push(format!("destroy_gbm_device:{gbm_device}"));
    }

    fn terminate_egl(&self, egl_handle: u64) {
        let mut s = self.state.lock().expect("lock counting fake");
        s.terminate_egl_count += 1;
        s.events.push(format!("terminate_egl:{egl_handle}"));
    }
}

#[test]
fn drop_releases_all_opened_handles_in_reverse_order() {
    let api = CountingFakeApi::new(false, false);
    {
        let _backend = DrmGbmEglBackend::new(
            Arc::clone(&api) as Arc<dyn DrmGbmEglApi>,
            "/dev/dri/card0",
            1920,
            1080,
        )
        .expect("init should succeed");
    }

    let (events, drm, gbm, egl) = api.snapshot();
    assert_eq!(drm, (1, 1));
    assert_eq!(gbm, (1, 1));
    assert_eq!(egl, (1, 1));
    assert_eq!(
        events,
        vec![
            "open_drm:/dev/dri/card0",
            "create_gbm_device:11",
            "init_egl:22",
            "terminate_egl:33",
            "destroy_gbm_device:22",
            "close_drm:11",
        ]
    );
}

#[test]
fn new_failure_at_init_egl_releases_gbm_and_drm_handles() {
    let api = CountingFakeApi::new(false, true);
    let result = DrmGbmEglBackend::new(
        Arc::clone(&api) as Arc<dyn DrmGbmEglApi>,
        "/dev/dri/card0",
        1920,
        1080,
    );
    assert!(result.is_err(), "init_egl failure must return Err");

    let (events, drm, gbm, egl) = api.snapshot();
    assert_eq!(drm, (1, 1));
    assert_eq!(gbm, (1, 1));
    assert_eq!(egl, (0, 0));
    assert_eq!(
        events,
        vec![
            "open_drm:/dev/dri/card0",
            "create_gbm_device:11",
            "init_egl_err:22",
            "destroy_gbm_device:22",
            "close_drm:11",
        ]
    );
}

#[test]
fn new_failure_at_create_gbm_releases_drm_handle() {
    let api = CountingFakeApi::new(true, false);
    let result = DrmGbmEglBackend::new(
        Arc::clone(&api) as Arc<dyn DrmGbmEglApi>,
        "/dev/dri/card0",
        1280,
        720,
    );
    assert!(result.is_err(), "create_gbm_device failure must return Err");

    let (events, drm, gbm, egl) = api.snapshot();
    assert_eq!(drm, (1, 1));
    assert_eq!(gbm, (0, 0));
    assert_eq!(egl, (0, 0));
    assert_eq!(
        events,
        vec![
            "open_drm:/dev/dri/card0",
            "create_gbm_device_err:11",
            "close_drm:11",
        ]
    );
}

#[test]
fn drm_error_unsupported_has_distinct_display_message() {
    let err = DrmError::Unsupported("no active bound EGL surface".into());
    assert!(matches!(err, DrmError::Unsupported(_)));
    let msg = err.to_string();
    assert!(
        msg.contains("unsupported"),
        "expected distinct unsupported message, got: {msg}"
    );
    assert!(msg.contains("no active bound EGL surface"));
}

//! Offline `[test-writer]` acceptance tests for Wave 1 slice `R6a` (`hal_drm_egl`):
//! injectable `DrmGbmEglApi` vtable (runtime `dlopen` shim for `libdrm.so.2`,
//! `libgbm.so.1`, `libEGL.so.1`), `PageFlipTracker` epoch tracking with
//! `SurfaceError::ContextReset { new_epoch }`, and `GlProcResolver` bridge export
//! compatible with `display::VideoRenderBridge::attach_gl`.
//!
//! Expected public API additions to `hal_drm_egl`:
//!
//! ```rust
//! use std::ffi::c_void;
//! use std::sync::Arc;
//! use contracts::display::{SurfaceError, ViewportSpec};
//! use crate::{DrmDisplayBackend, DrmError};
//!
//! pub const LIBDRM_SONAME: &str = "libdrm.so.2";
//! pub const LIBGBM_SONAME: &str = "libgbm.so.1";
//! pub const LIBEGL_SONAME: &str = "libEGL.so.1";
//!
//! /// Signature-compatible with `display::GlProcResolver` without adding a crate edge.
//! pub type GlProcResolver = Arc<dyn Fn(&str) -> *const c_void + Send + Sync>;
//!
//! pub trait DrmGbmEglApi: Send + Sync {
//!     fn open_drm(&self, card_path: &str) -> Result<u64, DrmError>;
//!     fn create_gbm_device(&self, drm_fd: u64) -> Result<u64, DrmError>;
//!     fn init_egl(&self, gbm_device: u64) -> Result<u64, DrmError>;
//!     fn page_flip(&self, egl_handle: u64, width: u32, height: u32) -> Result<(), DrmError>;
//!     fn get_proc_address(&self, symbol: &str) -> *const c_void;
//! }
//!
//! pub struct RuntimeDrmGbmEglApi { /* runtime dlopen handles, zero link-time deps */ }
//! impl RuntimeDrmGbmEglApi {
//!     pub fn required_libraries() -> &'static [&'static str];
//!     pub fn load() -> Result<Self, DrmError>;
//! }
//! impl DrmGbmEglApi for RuntimeDrmGbmEglApi { /* ... */ }
//!
//! pub struct PageFlipTracker { /* ... */ }
//! impl PageFlipTracker {
//!     pub fn new(initial_epoch: u64) -> Self;
//!     pub fn current_epoch(&self) -> u64;
//!     pub fn flip_count(&self) -> u64;
//!     pub fn record_flip(&self, expected_epoch: u64) -> Result<u64, SurfaceError>;
//!     pub fn advance_epoch(&self) -> u64;
//! }
//!
//! pub fn make_gl_proc_resolver(api: Arc<dyn DrmGbmEglApi>) -> GlProcResolver;
//!
//! pub struct DrmGbmEglBackend { /* ... */ }
//! impl DrmGbmEglBackend {
//!     pub fn new(
//!         api: Arc<dyn DrmGbmEglApi>,
//!         card_path: impl Into<String>,
//!         width: u32,
//!         height: u32,
//!     ) -> Result<Self, DrmError>;
//!     pub fn gl_proc_resolver(&self) -> GlProcResolver;
//!     pub fn flip_count(&self) -> u64;
//!     pub fn current_epoch(&self) -> u64;
//!     pub fn trigger_context_reset(&self, new_width: u32, new_height: u32) -> ViewportSpec;
//! }
//! impl DrmDisplayBackend for DrmGbmEglBackend { /* ... */ }
//! ```

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use contracts::display::{SurfaceError, ViewportSpec};
use hal_drm_egl::{
    make_gl_proc_resolver, DrmDisplayBackend, DrmError, DrmGbmEglApi, DrmGbmEglBackend,
    GlProcResolver, PageFlipTracker, RuntimeDrmGbmEglApi, LIBDRM_SONAME, LIBEGL_SONAME,
    LIBGBM_SONAME,
};

const FAKE_GL_GET_STRING_ADDR: usize = 0x1000_0001;
const FAKE_GL_BIND_FBO_ADDR: usize = 0x1000_0002;

#[derive(Default)]
struct FakeApiState {
    calls: Vec<String>,
    fail_next_flip: Option<String>,
    flips: Vec<(u64, u32, u32)>,
}

struct FakeDrmGbmEglApi {
    state: Mutex<FakeApiState>,
}

impl FakeDrmGbmEglApi {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(FakeApiState::default()),
        })
    }

    fn calls(&self) -> Vec<String> {
        self.state.lock().expect("lock fake api").calls.clone()
    }

    fn flips(&self) -> Vec<(u64, u32, u32)> {
        self.state.lock().expect("lock fake api").flips.clone()
    }

    fn fail_next_flip(&self, reason: &str) {
        self.state.lock().expect("lock fake api").fail_next_flip = Some(reason.to_string());
    }
}

impl DrmGbmEglApi for FakeDrmGbmEglApi {
    fn open_drm(&self, card_path: &str) -> Result<u64, DrmError> {
        self.state
            .lock()
            .expect("lock fake api")
            .calls
            .push(format!("open_drm:{card_path}"));
        Ok(10)
    }

    fn create_gbm_device(&self, drm_fd: u64) -> Result<u64, DrmError> {
        self.state
            .lock()
            .expect("lock fake api")
            .calls
            .push(format!("create_gbm_device:{drm_fd}"));
        Ok(20)
    }

    fn init_egl(&self, gbm_device: u64) -> Result<u64, DrmError> {
        self.state
            .lock()
            .expect("lock fake api")
            .calls
            .push(format!("init_egl:{gbm_device}"));
        Ok(30)
    }

    fn page_flip(&self, egl_handle: u64, width: u32, height: u32) -> Result<(), DrmError> {
        let mut state = self.state.lock().expect("lock fake api");
        state
            .calls
            .push(format!("page_flip:{egl_handle}:{width}x{height}"));
        if let Some(reason) = state.fail_next_flip.take() {
            return Err(DrmError::InvalidGeometry(reason));
        }
        state.flips.push((egl_handle, width, height));
        Ok(())
    }

    fn get_proc_address(&self, symbol: &str) -> *const c_void {
        self.state
            .lock()
            .expect("lock fake api")
            .calls
            .push(format!("get_proc_address:{symbol}"));
        match symbol {
            "glGetString" => FAKE_GL_GET_STRING_ADDR as *const c_void,
            "glBindFramebuffer" => FAKE_GL_BIND_FBO_ADDR as *const c_void,
            _ => std::ptr::null(),
        }
    }
}

fn assert_drm_backend<T: DrmDisplayBackend + Send + Sync>() {}
fn assert_drm_api<T: DrmGbmEglApi + Send + Sync>() {}

#[test]
fn runtime_library_names_and_loader_contract() {
    assert_drm_api::<RuntimeDrmGbmEglApi>();
    assert_eq!(LIBDRM_SONAME, "libdrm.so.2");
    assert_eq!(LIBGBM_SONAME, "libgbm.so.1");
    assert_eq!(LIBEGL_SONAME, "libEGL.so.1");
    assert_eq!(
        RuntimeDrmGbmEglApi::required_libraries(),
        &["libdrm.so.2", "libgbm.so.1", "libEGL.so.1"]
    );

    // Runtime dlopen must never panic even in headless environments without GPU libs.
    let loaded = RuntimeDrmGbmEglApi::load();
    if let Ok(api) = loaded {
        let resolver = make_gl_proc_resolver(Arc::new(api));
        let missing = resolver("nonexistent_symbol_r6a");
        assert!(missing.is_null());
    }
}

#[test]
fn drm_gbm_egl_backend_initializes_vtable_in_order_and_flips() {
    assert_drm_backend::<DrmGbmEglBackend>();
    let api = FakeDrmGbmEglApi::new();

    let backend = DrmGbmEglBackend::new(Arc::clone(&api) as Arc<dyn DrmGbmEglApi>, "/dev/dri/card0", 1920, 1080)
        .expect("fake DRM/GBM/EGL init should succeed");

    assert_eq!(
        api.calls(),
        vec![
            "open_drm:/dev/dri/card0".to_string(),
            "create_gbm_device:10".to_string(),
            "init_egl:20".to_string(),
        ]
    );
    assert_eq!(
        backend.viewport(),
        ViewportSpec {
            width: 1920,
            height: 1080,
            surface_epoch: 1,
        }
    );
    assert_eq!(backend.current_epoch(), 1);
    assert_eq!(backend.flip_count(), 0);

    backend
        .swap_buffers(1)
        .expect("swap_buffers at active epoch should succeed");
    assert_eq!(backend.flip_count(), 1);
    assert_eq!(api.flips(), vec![(30, 1920, 1080)]);
}

#[test]
fn page_flip_tracker_increments_epoch_and_propagates_context_reset() {
    let tracker = PageFlipTracker::new(1);
    assert_eq!(tracker.current_epoch(), 1);
    assert_eq!(tracker.flip_count(), 0);

    assert_eq!(tracker.record_flip(1), Ok(1));
    assert_eq!(tracker.flip_count(), 1);

    let new_epoch = tracker.advance_epoch();
    assert_eq!(new_epoch, 2);
    assert_eq!(tracker.current_epoch(), 2);

    assert_eq!(
        tracker.record_flip(1),
        Err(SurfaceError::ContextReset { new_epoch: 2 })
    );
    assert_eq!(tracker.flip_count(), 1);

    assert_eq!(
        tracker.record_flip(99),
        Err(SurfaceError::ContextReset { new_epoch: 2 })
    );
    assert_eq!(tracker.flip_count(), 1);

    assert_eq!(tracker.record_flip(2), Ok(2));
    assert_eq!(tracker.flip_count(), 2);
}

#[test]
fn drm_gbm_egl_backend_hotplug_and_context_reset_propagate_new_epoch() {
    let api = FakeDrmGbmEglApi::new();
    let backend = DrmGbmEglBackend::new(Arc::clone(&api) as Arc<dyn DrmGbmEglApi>, "/dev/dri/card0", 1920, 1080)
        .expect("fake init should succeed");

    assert_eq!(backend.swap_buffers(1), Ok(()));
    assert_eq!(backend.flip_count(), 1);

    let vp2 = backend.trigger_hotplug(1280, 720);
    assert_eq!(vp2.width, 1280);
    assert_eq!(vp2.height, 720);
    assert_eq!(vp2.surface_epoch, 2);
    assert_eq!(backend.viewport(), vp2);

    assert_eq!(
        backend.swap_buffers(1),
        Err(SurfaceError::ContextReset { new_epoch: 2 })
    );
    assert_eq!(backend.flip_count(), 1);
    assert_eq!(api.flips().len(), 1);

    let vp3 = backend.trigger_context_reset(3840, 2160);
    assert_eq!(vp3.width, 3840);
    assert_eq!(vp3.height, 2160);
    assert_eq!(vp3.surface_epoch, 3);
    assert_eq!(backend.current_epoch(), 3);

    assert_eq!(
        backend.swap_buffers(2),
        Err(SurfaceError::ContextReset { new_epoch: 3 })
    );
    assert_eq!(backend.swap_buffers(3), Ok(()));
    assert_eq!(backend.flip_count(), 2);
    assert_eq!(api.flips(), vec![(30, 1920, 1080), (30, 3840, 2160)]);
}

#[test]
fn gl_proc_resolver_bridge_resolves_symbols_and_matches_display_signature() {
    // Matches `display::VideoRenderBridge::attach_gl(resolver)` exact parameter signature.
    fn accept_display_gl_resolver(
        resolver: Arc<dyn Fn(&str) -> *const c_void + Send + Sync>,
    ) -> (*const c_void, *const c_void, *const c_void) {
        (
            resolver("glGetString"),
            resolver("glBindFramebuffer"),
            resolver("glUnknownR6a"),
        )
    }

    let api = FakeDrmGbmEglApi::new();
    let backend = DrmGbmEglBackend::new(Arc::clone(&api) as Arc<dyn DrmGbmEglApi>, "/dev/dri/card0", 1280, 720)
        .expect("fake init should succeed");

    let resolver: GlProcResolver = backend.gl_proc_resolver();
    let (p_get_string, p_bind_fbo, p_unknown) = accept_display_gl_resolver(Arc::clone(&resolver));
    assert_eq!(p_get_string, FAKE_GL_GET_STRING_ADDR as *const c_void);
    assert_eq!(p_bind_fbo, FAKE_GL_BIND_FBO_ADDR as *const c_void);
    assert!(p_unknown.is_null());

    let direct_resolver: GlProcResolver = make_gl_proc_resolver(api as Arc<dyn DrmGbmEglApi>);
    assert_eq!(
        direct_resolver("glGetString"),
        FAKE_GL_GET_STRING_ADDR as *const c_void
    );
    assert!(direct_resolver("glMissing").is_null());
}

#[test]
fn fake_backend_page_flip_error_does_not_increment_flip_count() {
    let api = FakeDrmGbmEglApi::new();
    let backend = DrmGbmEglBackend::new(Arc::clone(&api) as Arc<dyn DrmGbmEglApi>, "/dev/dri/card0", 1920, 1080)
        .expect("fake init should succeed");

    api.fail_next_flip("simulated EBUSY page flip");
    let result = backend.swap_buffers(1);
    assert!(result.is_err(), "failed page_flip must return an error");
    assert_eq!(backend.flip_count(), 0);
    assert!(api.flips().is_empty());

    assert_eq!(backend.swap_buffers(1), Ok(()));
    assert_eq!(backend.flip_count(), 1);
}
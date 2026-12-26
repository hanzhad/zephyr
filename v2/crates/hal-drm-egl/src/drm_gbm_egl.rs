//! Injectable DRM/GBM/EGL runtime `dlopen` vtable, epoch-tracked page flip state,
//! and `GlProcResolver` bridge export for `hal-drm-egl` (Law 3, zero link-time deps).

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use contracts::display::{SurfaceError, ViewportSpec};

use crate::{lock_unpoisoned, DrmDisplayBackend, DrmError};

/// Runtime shared library soname for libdrm.
pub const LIBDRM_SONAME: &str = "libdrm.so.2";
/// Runtime shared library soname for libgbm.
pub const LIBGBM_SONAME: &str = "libgbm.so.1";
/// Runtime shared library soname for libEGL.
pub const LIBEGL_SONAME: &str = "libEGL.so.1";

const REQUIRED_LIBRARIES: [&str; 3] = [LIBDRM_SONAME, LIBGBM_SONAME, LIBEGL_SONAME];

/// Signature-compatible with `display::GlProcResolver` without adding a crate edge.
pub type GlProcResolver = Arc<dyn Fn(&str) -> *const c_void + Send + Sync>;

/// Injectable vtable for DRM open, GBM creation, EGL init, page flips, and GL lookup.
pub trait DrmGbmEglApi: Send + Sync {
    fn open_drm(&self, card_path: &str) -> Result<u64, DrmError>;
    fn create_gbm_device(&self, drm_fd: u64) -> Result<u64, DrmError>;
    fn init_egl(&self, gbm_device: u64) -> Result<u64, DrmError>;
    fn page_flip(&self, egl_handle: u64, width: u32, height: u32) -> Result<(), DrmError>;
    fn get_proc_address(&self, symbol: &str) -> *const c_void;

    /// Releases a DRM file descriptor previously returned by [`Self::open_drm`].
    fn close_drm(&self, _drm_fd: u64) {}

    /// Releases a GBM device handle previously returned by [`Self::create_gbm_device`].
    fn destroy_gbm_device(&self, _gbm_device: u64) {}

    /// Terminates an EGL display handle previously returned by [`Self::init_egl`].
    fn terminate_egl(&self, _egl_handle: u64) {}

    /// Creates an EGL surface for the given display handle and dimensions.
    fn create_egl_surface(
        &self,
        _egl_handle: u64,
        _width: u32,
        _height: u32,
    ) -> Result<u64, DrmError> {
        Err(DrmError::Unsupported(
            "create_egl_surface is not implemented by this DrmGbmEglApi".into(),
        ))
    }

    /// Makes `surface_handle` current on `egl_handle`.
    fn make_current(&self, _egl_handle: u64, _surface_handle: u64) -> Result<(), DrmError> {
        Err(DrmError::Unsupported(
            "make_current is not implemented by this DrmGbmEglApi".into(),
        ))
    }

    /// Destroys an EGL surface previously returned by [`Self::create_egl_surface`].
    fn destroy_egl_surface(&self, _egl_handle: u64, _surface_handle: u64) {}
}

/// Builds a [`GlProcResolver`] closure backed by the given [`DrmGbmEglApi`].
pub fn make_gl_proc_resolver(api: Arc<dyn DrmGbmEglApi>) -> GlProcResolver {
    Arc::new(move |symbol: &str| api.get_proc_address(symbol))
}

#[derive(Debug)]
struct PageFlipState {
    current_epoch: u64,
    flip_count: u64,
}

/// Tracks the active surface epoch and total completed page flips.
#[derive(Debug)]
pub struct PageFlipTracker {
    state: Mutex<PageFlipState>,
}

impl PageFlipTracker {
    /// Creates a tracker starting at `initial_epoch` with zero flips recorded.
    pub fn new(initial_epoch: u64) -> Self {
        Self {
            state: Mutex::new(PageFlipState {
                current_epoch: initial_epoch,
                flip_count: 0,
            }),
        }
    }

    pub fn current_epoch(&self) -> u64 {
        lock_unpoisoned(&self.state).current_epoch
    }

    pub fn flip_count(&self) -> u64 {
        lock_unpoisoned(&self.state).flip_count
    }

    /// Records a flip if `expected_epoch` matches the active epoch; otherwise
    /// returns [`SurfaceError::ContextReset`] carrying the current epoch.
    pub fn record_flip(&self, expected_epoch: u64) -> Result<u64, SurfaceError> {
        let mut state = lock_unpoisoned(&self.state);
        if expected_epoch != state.current_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: state.current_epoch,
            });
        }
        state.flip_count = state.flip_count.saturating_add(1);
        Ok(state.flip_count)
    }

    /// Advances the surface epoch by one and returns the new epoch.
    pub fn advance_epoch(&self) -> u64 {
        let mut state = lock_unpoisoned(&self.state);
        let next = state
            .current_epoch
            .checked_add(1)
            .expect("surface_epoch overflow");
        state.current_epoch = next;
        next
    }
}

/// [`DrmDisplayBackend`] driving an injectable [`DrmGbmEglApi`] with epoch tracking.
pub struct DrmGbmEglBackend {
    api: Arc<dyn DrmGbmEglApi>,
    drm_fd: u64,
    gbm_device: u64,
    egl_handle: u64,
    tracker: PageFlipTracker,
    dimensions: Mutex<(u32, u32)>,
    active_surface: Mutex<Option<u64>>,
}

impl Drop for DrmGbmEglBackend {
    fn drop(&mut self) {
        if let Some(surface) = lock_unpoisoned(&self.active_surface).take() {
            self.api.destroy_egl_surface(self.egl_handle, surface);
        }
        self.api.terminate_egl(self.egl_handle);
        self.api.destroy_gbm_device(self.gbm_device);
        self.api.close_drm(self.drm_fd);
    }
}

impl DrmGbmEglBackend {
    /// Initializes DRM, GBM, and EGL through `api` in order, starting at epoch 1.
    ///
    /// On failure at any step, all previously acquired handles are released in
    /// reverse acquisition order before returning the error.
    pub fn new(
        api: Arc<dyn DrmGbmEglApi>,
        card_path: impl Into<String>,
        width: u32,
        height: u32,
    ) -> Result<Self, DrmError> {
        let drm_fd = api.open_drm(&card_path.into())?;
        let gbm_device = match api.create_gbm_device(drm_fd) {
            Ok(dev) => dev,
            Err(err) => {
                api.close_drm(drm_fd);
                return Err(err);
            }
        };
        let egl_handle = match api.init_egl(gbm_device) {
            Ok(handle) => handle,
            Err(err) => {
                api.destroy_gbm_device(gbm_device);
                api.close_drm(drm_fd);
                return Err(err);
            }
        };
        Ok(Self {
            api,
            drm_fd,
            gbm_device,
            egl_handle,
            tracker: PageFlipTracker::new(1),
            dimensions: Mutex::new((width, height)),
            active_surface: Mutex::new(None),
        })
    }

    pub fn gl_proc_resolver(&self) -> GlProcResolver {
        make_gl_proc_resolver(Arc::clone(&self.api))
    }

    pub fn flip_count(&self) -> u64 {
        self.tracker.flip_count()
    }

    pub fn current_epoch(&self) -> u64 {
        self.tracker.current_epoch()
    }

    /// Returns the handle of the currently bound EGL surface, if any.
    pub fn active_surface(&self) -> Option<u64> {
        *lock_unpoisoned(&self.active_surface)
    }

    /// Creates an EGL surface for the current dimensions, makes it current,
    /// and stores it as the active surface for teardown before `terminate_egl`.
    pub fn bind_egl_surface(&self) -> Result<u64, DrmError> {
        let (width, height) = *lock_unpoisoned(&self.dimensions);
        let surface = self.api.create_egl_surface(self.egl_handle, width, height)?;
        if let Err(err) = self.api.make_current(self.egl_handle, surface) {
            self.api.destroy_egl_surface(self.egl_handle, surface);
            return Err(err);
        }
        let previous = lock_unpoisoned(&self.active_surface).replace(surface);
        if let Some(prev_surface) = previous {
            self.api.destroy_egl_surface(self.egl_handle, prev_surface);
        }
        Ok(surface)
    }

    /// Advances the surface epoch and updates viewport dimensions.
    pub fn trigger_context_reset(&self, new_width: u32, new_height: u32) -> ViewportSpec {
        let mut dims = lock_unpoisoned(&self.dimensions);
        let new_epoch = self.tracker.advance_epoch();
        *dims = (new_width, new_height);
        ViewportSpec {
            width: new_width,
            height: new_height,
            surface_epoch: new_epoch,
        }
    }
}

impl DrmDisplayBackend for DrmGbmEglBackend {
    fn viewport(&self) -> ViewportSpec {
        let (width, height) = *lock_unpoisoned(&self.dimensions);
        ViewportSpec {
            width,
            height,
            surface_epoch: self.tracker.current_epoch(),
        }
    }

    fn swap_buffers(&self, expected_epoch: u64) -> Result<(), SurfaceError> {
        // Hold `dimensions` across check, flip, and record so reset cannot interleave.
        let dims = lock_unpoisoned(&self.dimensions);
        let current_epoch = self.tracker.current_epoch();
        if expected_epoch != current_epoch {
            return Err(SurfaceError::ContextReset {
                new_epoch: current_epoch,
            });
        }
        let (width, height) = *dims;
        self.api
            .page_flip(self.egl_handle, width, height)
            .map_err(|err| SurfaceError::UploadFailed {
                message: err.to_string(),
            })?;
        self.tracker.record_flip(expected_epoch).map(|_| ())
    }

    fn trigger_hotplug(&self, new_width: u32, new_height: u32) -> ViewportSpec {
        self.trigger_context_reset(new_width, new_height)
    }
}

#[cfg(unix)]
mod dynload {
    use std::ffi::{c_char, c_int, c_void, CStr, CString};

    const RTLD_NOW: c_int = 2;
    const RTLD_LOCAL: c_int = 0;

    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
        fn dlerror() -> *const c_char;
    }

    #[derive(Debug)]
    pub struct SharedLib {
        handle: *mut c_void,
    }

    unsafe impl Send for SharedLib {}
    unsafe impl Sync for SharedLib {}

    impl SharedLib {
        pub fn open(soname: &str) -> Result<Self, String> {
            let c_name = CString::new(soname)
                .map_err(|_| format!("library name contains NUL byte: {soname:?}"))?;
            // SAFETY: valid NUL-terminated string and POSIX flags.
            let handle = unsafe { dlopen(c_name.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
            if handle.is_null() {
                return Err(last_dlerror().unwrap_or_else(|| "unknown dlopen failure".to_string()));
            }
            Ok(Self { handle })
        }

        pub fn symbol(&self, name: &str) -> *const c_void {
            let Ok(c_name) = CString::new(name) else {
                return std::ptr::null();
            };
            // SAFETY: `self.handle` is a live `dlopen` handle and `c_name` is NUL-terminated.
            unsafe { dlsym(self.handle, c_name.as_ptr()) as *const c_void }
        }
    }

    impl Drop for SharedLib {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: `self.handle` was opened by `dlopen` and is closed once.
                unsafe {
                    let _ = dlclose(self.handle);
                }
            }
        }
    }

    fn last_dlerror() -> Option<String> {
        // SAFETY: `dlerror` returns NULL or a NUL-terminated diagnostic string.
        let ptr = unsafe { dlerror() };
        if ptr.is_null() {
            return None;
        }
        // SAFETY: non-null pointer from `dlerror` is a valid C string.
        Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
    }
}

/// Runtime `dlopen`-backed [`DrmGbmEglApi`] loading `libdrm.so.2`, `libgbm.so.1`,
/// and `libEGL.so.1` with zero link-time dependencies.
///
/// Note: in slice `R6a`, [`DrmGbmEglApi::page_flip`] returns
/// [`DrmError::Unsupported`] because EGL surface creation and binding
/// (`eglCreateWindowSurface` / `eglSwapBuffers` / `drmModePageFlip`) land in
/// slice `R6b`.
#[derive(Debug)]
pub struct RuntimeDrmGbmEglApi {
    #[cfg(unix)]
    _egl: dynload::SharedLib,
    #[cfg(unix)]
    gbm: dynload::SharedLib,
    #[cfg(unix)]
    _drm: dynload::SharedLib,
    #[cfg(unix)]
    gbm_destroy_device: *const c_void,
    #[cfg(unix)]
    egl_get_display: *const c_void,
    #[cfg(unix)]
    egl_initialize: *const c_void,
    #[cfg(unix)]
    egl_terminate: *const c_void,
    #[cfg(unix)]
    egl_get_proc_address: *const c_void,
}

unsafe impl Send for RuntimeDrmGbmEglApi {}
unsafe impl Sync for RuntimeDrmGbmEglApi {}

impl RuntimeDrmGbmEglApi {
    /// Returns the ordered list of shared library sonames required at runtime.
    pub fn required_libraries() -> &'static [&'static str] {
        &REQUIRED_LIBRARIES
    }

    /// Loads `libdrm.so.2`, `libgbm.so.1`, and `libEGL.so.1` via `dlopen` without panicking.
    pub fn load() -> Result<Self, DrmError> {
        #[cfg(unix)]
        {
            let drm = dynload::SharedLib::open(LIBDRM_SONAME)
                .map_err(|msg| DrmError::InvalidGeometry(format!("{LIBDRM_SONAME}: {msg}")))?;
            let gbm = dynload::SharedLib::open(LIBGBM_SONAME)
                .map_err(|msg| DrmError::InvalidGeometry(format!("{LIBGBM_SONAME}: {msg}")))?;
            let egl = dynload::SharedLib::open(LIBEGL_SONAME)
                .map_err(|msg| DrmError::InvalidGeometry(format!("{LIBEGL_SONAME}: {msg}")))?;
            let gbm_destroy_device = gbm.symbol("gbm_device_destroy");
            let egl_get_display = egl.symbol("eglGetDisplay");
            let egl_initialize = egl.symbol("eglInitialize");
            let egl_terminate = egl.symbol("eglTerminate");
            let egl_get_proc_address = egl.symbol("eglGetProcAddress");
            Ok(Self {
                _egl: egl,
                gbm,
                _drm: drm,
                gbm_destroy_device,
                egl_get_display,
                egl_initialize,
                egl_terminate,
                egl_get_proc_address,
            })
        }
        #[cfg(not(unix))]
        Err(DrmError::InvalidGeometry(
            "runtime DRM/GBM/EGL dlopen requires a Unix target".to_string(),
        ))
    }
}

impl DrmGbmEglApi for RuntimeDrmGbmEglApi {
    fn open_drm(&self, card_path: &str) -> Result<u64, DrmError> {
        #[cfg(unix)]
        {
            use std::os::unix::io::IntoRawFd;
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(card_path)?;
            Ok(file.into_raw_fd() as u64)
        }
        #[cfg(not(unix))]
        {
            let _ = card_path;
            Err(DrmError::InvalidGeometry("open_drm requires Unix".into()))
        }
    }

    fn create_gbm_device(&self, drm_fd: u64) -> Result<u64, DrmError> {
        #[cfg(unix)]
        {
            type GbmCreateFn = unsafe extern "C" fn(std::ffi::c_int) -> *mut c_void;
            let sym = self.gbm.symbol("gbm_create_device");
            if sym.is_null() {
                return Err(DrmError::InvalidGeometry("missing gbm_create_device".into()));
            }
            // SAFETY: resolved from `libgbm.so.1` matching GBM C ABI.
            let create: GbmCreateFn = unsafe { std::mem::transmute(sym) };
            let dev = unsafe { create(drm_fd as std::ffi::c_int) };
            if dev.is_null() {
                return Err(DrmError::InvalidGeometry("gbm_create_device returned NULL".into()));
            }
            Ok(dev as usize as u64)
        }
        #[cfg(not(unix))]
        {
            let _ = drm_fd;
            Err(DrmError::InvalidGeometry("create_gbm_device requires Unix".into()))
        }
    }

    fn init_egl(&self, gbm_device: u64) -> Result<u64, DrmError> {
        #[cfg(unix)]
        {
            use std::ffi::c_int;
            type GetDisplayFn = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
            type InitializeFn = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int) -> c_int;
            if self.egl_get_display.is_null() || self.egl_initialize.is_null() {
                return Err(DrmError::InvalidGeometry("missing EGL init symbols".into()));
            }
            // SAFETY: resolved from `libEGL.so.1` matching EGL C ABI.
            let get_display: GetDisplayFn = unsafe { std::mem::transmute(self.egl_get_display) };
            let initialize: InitializeFn = unsafe { std::mem::transmute(self.egl_initialize) };
            let display = unsafe { get_display(gbm_device as usize as *mut c_void) };
            if display.is_null() {
                return Err(DrmError::InvalidGeometry("eglGetDisplay returned EGL_NO_DISPLAY".into()));
            }
            let (mut major, mut minor): (c_int, c_int) = (0, 0);
            if unsafe { initialize(display, &mut major, &mut minor) } == 0 {
                self.terminate_egl(display as usize as u64);
                return Err(DrmError::InvalidGeometry("eglInitialize returned EGL_FALSE".into()));
            }
            Ok(display as usize as u64)
        }
        #[cfg(not(unix))]
        {
            let _ = gbm_device;
            Err(DrmError::InvalidGeometry("init_egl requires Unix".into()))
        }
    }

    fn page_flip(&self, egl_handle: u64, width: u32, height: u32) -> Result<(), DrmError> {
        if egl_handle == 0 || width == 0 || height == 0 {
            return Err(DrmError::InvalidGeometry(format!(
                "invalid page_flip args: handle={egl_handle} {width}x{height}"
            )));
        }
        Err(DrmError::Unsupported(
            "RuntimeDrmGbmEglApi::page_flip requires an active bound EGL surface (created in slice R6b)".into(),
        ))
    }

    fn get_proc_address(&self, symbol: &str) -> *const c_void {
        #[cfg(unix)]
        {
            type GetProcFn = unsafe extern "C" fn(*const std::ffi::c_char) -> *const c_void;
            if self.egl_get_proc_address.is_null() {
                return std::ptr::null();
            }
            let Ok(c_sym) = std::ffi::CString::new(symbol) else {
                return std::ptr::null();
            };
            // SAFETY: resolved from `libEGL.so.1` matching `eglGetProcAddress` ABI.
            let get_proc: GetProcFn = unsafe { std::mem::transmute(self.egl_get_proc_address) };
            unsafe { get_proc(c_sym.as_ptr()) }
        }
        #[cfg(not(unix))]
        {
            let _ = symbol;
            std::ptr::null()
        }
    }

    fn close_drm(&self, drm_fd: u64) {
        #[cfg(unix)]
        {
            use std::os::unix::io::FromRawFd;
            if drm_fd > 0 && drm_fd <= i32::MAX as u64 {
                // SAFETY: `drm_fd` was returned by `open_drm` via `into_raw_fd()`
                // and is released exactly once.
                unsafe {
                    let _ = std::fs::File::from_raw_fd(drm_fd as std::ffi::c_int);
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = drm_fd;
        }
    }

    fn destroy_gbm_device(&self, gbm_device: u64) {
        #[cfg(unix)]
        {
            if gbm_device == 0 || self.gbm_destroy_device.is_null() {
                return;
            }
            type GbmDestroyFn = unsafe extern "C" fn(*mut c_void);
            // SAFETY: resolved from `libgbm.so.1` matching `gbm_device_destroy` ABI.
            let destroy: GbmDestroyFn = unsafe { std::mem::transmute(self.gbm_destroy_device) };
            unsafe { destroy(gbm_device as usize as *mut c_void) };
        }
        #[cfg(not(unix))]
        {
            let _ = gbm_device;
        }
    }

    fn terminate_egl(&self, egl_handle: u64) {
        #[cfg(unix)]
        {
            use std::ffi::c_int;
            if egl_handle == 0 || self.egl_terminate.is_null() {
                return;
            }
            type TerminateFn = unsafe extern "C" fn(*mut c_void) -> c_int;
            // SAFETY: resolved from `libEGL.so.1` matching `eglTerminate` ABI.
            let terminate: TerminateFn = unsafe { std::mem::transmute(self.egl_terminate) };
            unsafe {
                let _ = terminate(egl_handle as usize as *mut c_void);
            }
        }
        #[cfg(not(unix))]
        {
            let _ = egl_handle;
        }
    }
}

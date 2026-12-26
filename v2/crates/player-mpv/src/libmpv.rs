//! Runtime-loaded `libmpv.so.2` playback driver with an injectable [`MpvApi`] vtable.
//!
//! No link-time `-lmpv` dependency is used: [`LibMpvDriver::open_default`] resolves
//! `mpv_*` symbols at runtime via `dlopen("libmpv.so.2")` and `dlsym`.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr;

use crate::{redact_mpv_log_line, MpvDriver, MpvError, DEFAULT_VOLUME};

/// Shared-library soname loaded at runtime on Linux/Pi targets.
pub const LIBMPV_SONAME: &str = "libmpv.so.2";

/// `mpv_event_id` value indicating no event is pending.
pub const MPV_EVENT_NONE: c_int = 0;

/// `mpv_event_id` value for a formatted log message (`mpv_event_log_message`).
pub const MPV_EVENT_LOG_MESSAGE: c_int = 2;

/// Minimum log level requested from `libmpv` so stream/auth lines are observed and redacted.
pub const MPV_LOG_LEVEL_INFO: &str = "info";

/// Maximum number of redacted log lines retained in memory by [`LibMpvDriver`].
pub const MAX_REDACTED_LOGS: usize = 256;

/// Pi 3B+ safe initialization options applied before `mpv_initialize`.
pub const PI_INIT_OPTIONS: &[(&str, &str)] = &[
    ("demuxer-max-bytes", "33554432"),
    ("ao", "alsa"),
    ("audio-device", "alsa/plughw:vc4hdmi"),
    ("softvol", "yes"),
    ("ytdl", "no"),
    ("osc", "no"),
    ("osd-level", "0"),
    ("idle", "yes"),
];

/// Opaque `mpv_handle` pointer target matching `libmpv/client.h`.
#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

/// C-ABI mirror of `struct mpv_event` from `libmpv/client.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

/// C-ABI mirror of `struct mpv_event_log_message` from `libmpv/client.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEventLogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: c_int,
}

/// Injectable function-pointer table covering the `libmpv` C API subset used here.
#[derive(Clone, Copy)]
pub struct MpvApi {
    pub create: unsafe extern "C" fn() -> *mut MpvHandle,
    pub initialize: unsafe extern "C" fn(ctx: *mut MpvHandle) -> c_int,
    pub terminate_destroy: unsafe extern "C" fn(ctx: *mut MpvHandle),
    pub set_option_string: unsafe extern "C" fn(
        ctx: *mut MpvHandle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int,
    pub command: unsafe extern "C" fn(ctx: *mut MpvHandle, args: *const *const c_char) -> c_int,
    pub set_property_string: unsafe extern "C" fn(
        ctx: *mut MpvHandle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int,
    pub request_log_messages:
        unsafe extern "C" fn(ctx: *mut MpvHandle, min_level: *const c_char) -> c_int,
    pub wait_event: unsafe extern "C" fn(ctx: *mut MpvHandle, timeout: f64) -> *mut MpvEvent,
}

#[cfg(unix)]
struct DynamicLib {
    handle: *mut c_void,
}

#[cfg(unix)]
impl DynamicLib {
    fn open(soname: &str) -> Result<Self, MpvError> {
        let c_name = to_cstring(soname, "soname")?;
        // SAFETY: `c_name` is a valid NUL-terminated string; `RTLD_NOW | RTLD_LOCAL`
        // resolves symbols eagerly without polluting the global symbol namespace.
        let handle = unsafe { libc::dlopen(c_name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if handle.is_null() {
            let reason = unsafe { last_dlerror() }.unwrap_or_else(|| "unknown dlopen error".into());
            return Err(MpvError::Driver(format!(
                "failed to dlopen '{soname}': {reason}"
            )));
        }
        Ok(Self { handle })
    }

    unsafe fn load_symbol<T: Copy>(&self, symbol: &str) -> Result<T, MpvError> {
        let c_sym = to_cstring(symbol, "symbol")?;
        let ptr = libc::dlsym(self.handle, c_sym.as_ptr());
        if ptr.is_null() {
            let reason = last_dlerror().unwrap_or_else(|| "symbol not found".into());
            return Err(MpvError::Driver(format!(
                "failed to resolve '{symbol}': {reason}"
            )));
        }
        Ok(std::mem::transmute_copy(&ptr))
    }
}

#[cfg(unix)]
impl Drop for DynamicLib {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: `self.handle` was returned by `dlopen` and is closed once on drop,
            // after `mpv_terminate_destroy` has already run in `LibMpvDriver::drop`.
            unsafe {
                libc::dlclose(self.handle);
            }
            self.handle = ptr::null_mut();
        }
    }
}

#[cfg(unix)]
unsafe fn last_dlerror() -> Option<String> {
    let err = libc::dlerror();
    if err.is_null() {
        None
    } else {
        Some(CStr::from_ptr(err).to_string_lossy().into_owned())
    }
}

/// Playback driver backed by an injectable [`MpvApi`] table or runtime-loaded `libmpv.so.2`.
pub struct LibMpvDriver {
    api: MpvApi,
    ctx: *mut MpvHandle,
    #[cfg(unix)]
    _lib: Option<DynamicLib>,
    redacted_logs: Vec<String>,
}

// SAFETY: `MpvHandle` is only accessed through `&mut self` methods on `LibMpvDriver`.
unsafe impl Send for LibMpvDriver {}

impl std::fmt::Debug for LibMpvDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibMpvDriver")
            .field("initialized", &(!self.ctx.is_null()))
            .field("redacted_log_count", &self.redacted_logs.len())
            .finish()
    }
}

impl LibMpvDriver {
    /// Dynamically loads [`LIBMPV_SONAME`] via `dlopen` and initializes a driver instance.
    #[cfg(unix)]
    pub fn open_default() -> Result<Self, MpvError> {
        Self::open_soname(LIBMPV_SONAME)
    }

    /// Dynamically loads a specific `libmpv` shared library path/soname via `dlopen`.
    #[cfg(unix)]
    pub fn open_soname(soname: &str) -> Result<Self, MpvError> {
        let lib = DynamicLib::open(soname)?;
        // SAFETY: Symbol signatures match `libmpv/client.h` for `libmpv.so.2`.
        let api = unsafe {
            MpvApi {
                create: lib.load_symbol("mpv_create")?,
                initialize: lib.load_symbol("mpv_initialize")?,
                terminate_destroy: lib.load_symbol("mpv_terminate_destroy")?,
                set_option_string: lib.load_symbol("mpv_set_option_string")?,
                command: lib.load_symbol("mpv_command")?,
                set_property_string: lib.load_symbol("mpv_set_property_string")?,
                request_log_messages: lib.load_symbol("mpv_request_log_messages")?,
                wait_event: lib.load_symbol("mpv_wait_event")?,
            }
        };
        let mut driver = Self::from_api(api)?;
        driver._lib = Some(lib);
        Ok(driver)
    }

    /// Constructs a driver from an injected [`MpvApi`] vtable and applies [`PI_INIT_OPTIONS`].
    pub fn from_api(api: MpvApi) -> Result<Self, MpvError> {
        // SAFETY: `api.create` returns an owned `mpv_handle` or null on failure.
        let ctx = unsafe { (api.create)() };
        if ctx.is_null() {
            return Err(MpvError::Driver("mpv_create returned null".to_string()));
        }

        let driver = Self {
            api,
            ctx,
            #[cfg(unix)]
            _lib: None,
            redacted_logs: Vec::new(),
        };

        for &(name, value) in PI_INIT_OPTIONS {
            driver.set_option_string(name, value)?;
        }

        let level = to_cstring(MPV_LOG_LEVEL_INFO, "log level")?;
        // SAFETY: `driver.ctx` is a live handle and `level` is NUL-terminated.
        let rc = unsafe { (driver.api.request_log_messages)(driver.ctx, level.as_ptr()) };
        if rc < 0 {
            return Err(MpvError::Driver(format!(
                "mpv_request_log_messages failed with code {rc}"
            )));
        }

        // SAFETY: All options were applied and `driver.ctx` is valid.
        let init_rc = unsafe { (driver.api.initialize)(driver.ctx) };
        if init_rc < 0 {
            return Err(MpvError::Driver(format!(
                "mpv_initialize failed with code {init_rc}"
            )));
        }

        Ok(driver)
    }

    /// Polls events from `libmpv`, draining non-log events until a `MPV_EVENT_LOG_MESSAGE`
    /// is found or the queue is empty (`null` pointer or `MPV_EVENT_NONE`).
    pub fn poll_event(&mut self, timeout_sec: f64) -> Option<String> {
        let mut next_timeout = timeout_sec;
        loop {
            // SAFETY: `self.ctx` is a live handle owned by `self`.
            let ev_ptr = unsafe { (self.api.wait_event)(self.ctx, next_timeout) };
            next_timeout = 0.0;
            if ev_ptr.is_null() {
                return None;
            }
            // SAFETY: `ev_ptr` points to a valid `MpvEvent` owned by libmpv until the next call.
            let event = unsafe { *ev_ptr };
            if event.event_id == MPV_EVENT_NONE {
                return None;
            }
            if event.event_id != MPV_EVENT_LOG_MESSAGE || event.data.is_null() {
                continue;
            }

            // SAFETY: When `event_id == MPV_EVENT_LOG_MESSAGE`, `data` points to `MpvEventLogMessage`.
            let msg = unsafe { &*(event.data.cast::<MpvEventLogMessage>()) };
            if msg.text.is_null() {
                continue;
            }

            // SAFETY: `msg.text` is a NUL-terminated C string valid for the duration of this event.
            let raw_text = unsafe { CStr::from_ptr(msg.text) }.to_string_lossy();
            let redacted = redact_mpv_log_line(&raw_text);
            if self.redacted_logs.len() >= MAX_REDACTED_LOGS {
                let overflow = self.redacted_logs.len() + 1 - MAX_REDACTED_LOGS;
                self.redacted_logs.drain(..overflow);
            }
            self.redacted_logs.push(redacted.clone());
            return Some(redacted);
        }
    }

    /// Returns all redacted log lines observed via [`Self::poll_event`].
    pub fn redacted_logs(&self) -> &[String] {
        &self.redacted_logs
    }

    fn set_option_string(&self, name: &str, value: &str) -> Result<(), MpvError> {
        let c_name = to_cstring(name, "option name")?;
        let c_val = to_cstring(value, "option value")?;
        // SAFETY: `self.ctx` is valid and both strings are NUL-terminated.
        let rc = unsafe { (self.api.set_option_string)(self.ctx, c_name.as_ptr(), c_val.as_ptr()) };
        if rc < 0 {
            return Err(MpvError::Driver(format!(
                "mpv_set_option_string({name}) failed with code {rc}"
            )));
        }
        Ok(())
    }

    fn set_property_string(&self, name: &str, value: &str) -> Result<(), MpvError> {
        let c_name = to_cstring(name, "property name")?;
        let c_val = to_cstring(value, "property value")?;
        // SAFETY: `self.ctx` is valid and both strings are NUL-terminated.
        let rc =
            unsafe { (self.api.set_property_string)(self.ctx, c_name.as_ptr(), c_val.as_ptr()) };
        if rc < 0 {
            return Err(MpvError::Driver(format!(
                "mpv_set_property_string({name}) failed with code {rc}"
            )));
        }
        Ok(())
    }

    fn send_command(&self, args: &[&str]) -> Result<(), MpvError> {
        let c_args: Vec<CString> = args
            .iter()
            .map(|a| to_cstring(a, "command arg"))
            .collect::<Result<_, _>>()?;
        let mut ptrs: Vec<*const c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(ptr::null());
        // SAFETY: `self.ctx` is valid and `ptrs` is a NULL-terminated array of valid C strings.
        let rc = unsafe { (self.api.command)(self.ctx, ptrs.as_ptr()) };
        if rc < 0 {
            return Err(MpvError::Driver(format!(
                "mpv_command({}) failed with code {rc}",
                args.first().copied().unwrap_or("")
            )));
        }
        Ok(())
    }
}

impl Drop for LibMpvDriver {
    fn drop(&mut self) {
        if !self.ctx.is_null() {
            // SAFETY: `self.ctx` is owned by `self` and destroyed exactly once before `_lib` drops.
            unsafe {
                (self.api.terminate_destroy)(self.ctx);
            }
            self.ctx = ptr::null_mut();
        }
    }
}

impl MpvDriver for LibMpvDriver {
    fn load_file(&mut self, url: &str) -> Result<(), MpvError> {
        self.send_command(&["loadfile", url, "replace"])
    }

    fn set_paused(&mut self, paused: bool) -> Result<(), MpvError> {
        self.set_property_string("pause", if paused { "yes" } else { "no" })
    }

    fn seek_ms(&mut self, position_ms: u64) -> Result<(), MpvError> {
        let secs = format!("{:.3}", position_ms as f64 / 1000.0);
        self.send_command(&["seek", &secs, "absolute"])
    }

    fn set_volume(&mut self, volume: u8) -> Result<(), MpvError> {
        let clamped = volume.min(DEFAULT_VOLUME).to_string();
        self.set_property_string("volume", &clamped)
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), MpvError> {
        self.set_property_string("mute", if muted { "yes" } else { "no" })
    }

    fn stop(&mut self) -> Result<(), MpvError> {
        self.send_command(&["stop"])
    }

    fn release_video_handle(&mut self) -> Result<(), MpvError> {
        Ok(())
    }
}

fn to_cstring(value: &str, label: &str) -> Result<CString, MpvError> {
    CString::new(value)
        .map_err(|_| MpvError::Driver(format!("{label} contains interior NUL byte")))
}

//! Runtime-loaded `libmpv.so.2` playback driver with an injectable [`MpvApi`] vtable.
//!
//! No link-time `-lmpv` dependency is used: [`LibMpvDriver::open_default`] resolves
//! `mpv_*` symbols at runtime via `dlopen("libmpv.so.2")` and `dlsym`.

use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};

use contracts::common::PlaybackGen;

use crate::{redact_mpv_log_line, MpvDriver, MpvError, DEFAULT_VOLUME};

/// Shared-library soname loaded at runtime on Linux/Pi targets.
pub const LIBMPV_SONAME: &str = "libmpv.so.2";

/// `mpv_event_id` value indicating no event is pending.
pub const MPV_EVENT_NONE: c_int = 0;

/// `mpv_event_id` value requesting clean shutdown.
pub const MPV_EVENT_SHUTDOWN: c_int = 1;

/// `mpv_event_id` value for a formatted log message (`mpv_event_log_message`).
pub const MPV_EVENT_LOG_MESSAGE: c_int = 2;

/// `mpv_event_id` emitted when loading a file begins.
pub const MPV_EVENT_START_FILE: c_int = 6;

/// `mpv_event_id` emitted when a file ends or fails to load.
pub const MPV_EVENT_END_FILE: c_int = 7;

/// `mpv_event_id` emitted once a file is loaded and ready for playback.
pub const MPV_EVENT_FILE_LOADED: c_int = 8;

/// `mpv_event_id` emitted when an observed property changes.
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

/// `mpv_format` value for an `f64` double property payload.
pub const MPV_FORMAT_DOUBLE: c_int = 5;

/// `mpv_end_file_reason` values matching `libmpv/client.h`.
pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_STOP: c_int = 2;
pub const MPV_END_FILE_REASON_QUIT: c_int = 3;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;
pub const MPV_END_FILE_REASON_REDIRECT: c_int = 5;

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

/// C-ABI mirror of `struct mpv_event_property` from `libmpv/client.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

/// C-ABI mirror of `struct mpv_event_end_file` from `libmpv/client.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEventEndFile {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

/// Extended `libmpv` function-pointer table used by the async event pump.
#[derive(Clone, Copy)]
pub struct MpvPumpApi {
    pub observe_property: unsafe extern "C" fn(
        ctx: *mut MpvHandle,
        reply_userdata: u64,
        name: *const c_char,
        format: c_int,
    ) -> c_int,
    pub command_async: unsafe extern "C" fn(
        ctx: *mut MpvHandle,
        reply_userdata: u64,
        args: *const *const c_char,
    ) -> c_int,
    pub wakeup: unsafe extern "C" fn(ctx: *mut MpvHandle),
}

/// Fenced playback event emitted by the background `libmpv` event pump.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaEvent {
    FileLoaded { gen: PlaybackGen },
    PositionChanged { gen: PlaybackGen, position_sec: f64 },
    EndOfFile { gen: PlaybackGen, reason: c_int, error: c_int },
    Shutdown,
}

#[derive(Default)]
struct PumpState {
    active_gen: Option<PlaybackGen>,
    current_file_gen: Option<PlaybackGen>,
    pending_starts: VecDeque<PlaybackGen>,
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
    pump_api: Option<MpvPumpApi>,
    ctx: *mut MpvHandle,
    #[cfg(unix)]
    _lib: Option<DynamicLib>,
    redacted_logs: Arc<Mutex<Vec<String>>>,
    time_pos_observed: bool,
    pump_state: Arc<Mutex<PumpState>>,
    pump_stop: Arc<AtomicBool>,
    pump_thread: Option<JoinHandle<()>>,
}

// SAFETY: `MpvHandle` is only accessed through `&mut self` methods on `LibMpvDriver`.
unsafe impl Send for LibMpvDriver {}

impl std::fmt::Debug for LibMpvDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redacted_log_count = self
            .redacted_logs
            .lock()
            .map(|logs| logs.len())
            .unwrap_or(0);
        f.debug_struct("LibMpvDriver")
            .field("initialized", &(!self.ctx.is_null()))
            .field("redacted_log_count", &redacted_log_count)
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
        // SAFETY: Pump symbol signatures match `libmpv/client.h` for `libmpv.so.2`.
        let pump_api = unsafe {
            MpvPumpApi {
                observe_property: lib.load_symbol("mpv_observe_property")?,
                command_async: lib.load_symbol("mpv_command_async")?,
                wakeup: lib.load_symbol("mpv_wakeup")?,
            }
        };
        let mut driver = Self::from_api_with_pump(api, pump_api)?;
        driver._lib = Some(lib);
        Ok(driver)
    }

    /// Constructs a driver from an injected [`MpvApi`] vtable and applies [`PI_INIT_OPTIONS`].
    pub fn from_api(api: MpvApi) -> Result<Self, MpvError> {
        Self::from_api_inner(api, None)
    }

    /// Constructs a driver with an injected [`MpvApi`] and [`MpvPumpApi`] vtable.
    pub fn from_api_with_pump(api: MpvApi, pump_api: MpvPumpApi) -> Result<Self, MpvError> {
        Self::from_api_inner(api, Some(pump_api))
    }

    fn from_api_inner(api: MpvApi, pump_api: Option<MpvPumpApi>) -> Result<Self, MpvError> {
        // SAFETY: `api.create` returns an owned `mpv_handle` or null on failure.
        let ctx = unsafe { (api.create)() };
        if ctx.is_null() {
            return Err(MpvError::Driver("mpv_create returned null".to_string()));
        }

        let driver = Self {
            api,
            pump_api,
            ctx,
            #[cfg(unix)]
            _lib: None,
            redacted_logs: Arc::new(Mutex::new(Vec::new())),
            time_pos_observed: false,
            pump_state: Arc::new(Mutex::new(PumpState::default())),
            pump_stop: Arc::new(AtomicBool::new(false)),
            pump_thread: None,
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
        if self.pump_thread.is_some() {
            return None;
        }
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
            if event.event_id != MPV_EVENT_LOG_MESSAGE {
                continue;
            }

            if let Some(redacted) = record_log_event(&event, &self.redacted_logs) {
                return Some(redacted);
            }
        }
    }

    /// Starts the background `libmpv` event pump and observes `time-pos`.
    pub fn start_event_pump(&mut self) -> Result<mpsc::Receiver<MediaEvent>, MpvError> {
        if self.pump_thread.is_some() {
            return Err(MpvError::Driver("event pump already running".to_string()));
        }
        let pump_api = self
            .pump_api
            .ok_or_else(|| MpvError::Driver("pump API not available".to_string()))?;
        if !self.time_pos_observed {
            let prop = to_cstring("time-pos", "property name")?;
            // SAFETY: `self.ctx` is live and `prop` is NUL-terminated.
            let rc = unsafe {
                (pump_api.observe_property)(self.ctx, 0, prop.as_ptr(), MPV_FORMAT_DOUBLE)
            };
            if rc < 0 {
                return Err(MpvError::Driver(format!(
                    "mpv_observe_property(time-pos) failed with code {rc}"
                )));
            }
            self.time_pos_observed = true;
        }

        self.pump_stop.store(false, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        let wait_event = self.api.wait_event;
        let ctx_addr = self.ctx as usize;
        let state = Arc::clone(&self.pump_state);
        let stop = Arc::clone(&self.pump_stop);
        let logs = Arc::clone(&self.redacted_logs);

        let handle = thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                // SAFETY: `ctx_addr` remains valid until `stop_event_pump` joins this thread.
                let ev_ptr = unsafe { wait_event(ctx_addr as *mut MpvHandle, 1.0) };
                if ev_ptr.is_null() {
                    continue;
                }
                // SAFETY: `ev_ptr` is owned by libmpv until the next `wait_event` call.
                let event = unsafe { *ev_ptr };
                match event.event_id {
                    MPV_EVENT_NONE => continue,
                    MPV_EVENT_SHUTDOWN => {
                        let _ = tx.send(MediaEvent::Shutdown);
                        break;
                    }
                    MPV_EVENT_LOG_MESSAGE => {
                        let _ = record_log_event(&event, &logs);
                    }
                    MPV_EVENT_START_FILE => {
                        let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                        s.current_file_gen = s.pending_starts.pop_front();
                    }
                    MPV_EVENT_FILE_LOADED => {
                        let gen_opt = {
                            let s = state.lock().unwrap_or_else(|e| e.into_inner());
                            active_match(s.current_file_gen, s.active_gen)
                        };
                        if let Some(gen) = gen_opt {
                            let _ = tx.send(MediaEvent::FileLoaded { gen });
                        }
                    }
                    MPV_EVENT_PROPERTY_CHANGE if !event.data.is_null() => {
                        // SAFETY: `data` points to `MpvEventProperty` for `PROPERTY_CHANGE`.
                        let p = unsafe { &*(event.data.cast::<MpvEventProperty>()) };
                        if p.name.is_null() || p.format != MPV_FORMAT_DOUBLE || p.data.is_null() {
                            continue;
                        }
                        if unsafe { CStr::from_ptr(p.name) }.to_bytes() != b"time-pos" {
                            continue;
                        }
                        // SAFETY: `format == MPV_FORMAT_DOUBLE` guarantees `data` points to `f64`.
                        let position_sec = unsafe { *(p.data.cast::<f64>()) };
                        let gen_opt = {
                            let s = state.lock().unwrap_or_else(|e| e.into_inner());
                            active_match(s.current_file_gen, s.active_gen)
                        };
                        if let Some(gen) = gen_opt {
                            let _ = tx.send(MediaEvent::PositionChanged { gen, position_sec });
                        }
                    }
                    MPV_EVENT_END_FILE => {
                        let (reason, error) = if !event.data.is_null() {
                            // SAFETY: `data` points to `MpvEventEndFile` for `END_FILE`.
                            let end = unsafe { &*(event.data.cast::<MpvEventEndFile>()) };
                            (end.reason, end.error)
                        } else {
                            (0, event.error)
                        };
                        let gen_opt = {
                            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                            let cur = s.current_file_gen.take();
                            active_match(cur, s.active_gen)
                        };
                        if let Some(gen) = gen_opt {
                            let _ = tx.send(MediaEvent::EndOfFile { gen, reason, error });
                        }
                    }
                    _ => {}
                }
            }
        });
        self.pump_thread = Some(handle);
        Ok(rx)
    }

    /// Signals the background event pump to stop, calls `mpv_wakeup`, and joins it.
    pub fn stop_event_pump(&mut self) {
        self.pump_stop.store(true, Ordering::SeqCst);
        if let Some(pump_api) = self.pump_api {
            if !self.ctx.is_null() {
                // SAFETY: `self.ctx` is live until joined and destroyed in `Drop`.
                unsafe { (pump_api.wakeup)(self.ctx) };
            }
        }
        if let Some(handle) = self.pump_thread.take() {
            let _ = handle.join();
        }
    }

    /// Queues `gen` before calling `loadfile` and rolls it back if `loadfile` fails.
    pub fn load_file_for_gen(&mut self, url: &str, gen: PlaybackGen) -> Result<(), MpvError> {
        let prev_active = {
            let mut s = self.pump_state.lock().unwrap_or_else(|e| e.into_inner());
            let prev = s.active_gen;
            s.pending_starts.push_back(gen);
            s.active_gen = Some(gen);
            prev
        };
        let res = self.send_command(&["loadfile", url, "replace"]);
        if res.is_err() {
            let mut s = self.pump_state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pos) = s.pending_starts.iter().rposition(|g| *g == gen) {
                s.pending_starts.remove(pos);
            }
            if s.active_gen == Some(gen) {
                s.active_gen = prev_active;
            }
        }
        res
    }

    /// Stops playback asynchronously via `mpv_command_async(["stop"])`.
    pub fn stop_nonblocking(&mut self) -> Result<(), MpvError> {
        let pump_api = self
            .pump_api
            .ok_or_else(|| MpvError::Driver("pump API not available".to_string()))?;
        let cmd = to_cstring("stop", "command arg")?;
        let ptrs: [*const c_char; 2] = [cmd.as_ptr(), ptr::null()];
        // SAFETY: `self.ctx` is live and `ptrs` is NULL-terminated.
        let rc = unsafe { (pump_api.command_async)(self.ctx, 0, ptrs.as_ptr()) };
        if rc < 0 {
            return Err(MpvError::Driver(format!(
                "mpv_command_async(stop) failed with code {rc}"
            )));
        }
        Ok(())
    }

    /// Updates the live `audio-device` property.
    pub fn set_audio_device(&mut self, device: &str) -> Result<(), MpvError> {
        self.set_property_string("audio-device", device)
    }

    /// Returns all redacted log lines observed via [`Self::poll_event`] or the background event pump.
    pub fn redacted_logs(&self) -> Vec<String> {
        self.redacted_logs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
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
        self.stop_event_pump();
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

fn record_log_event(event: &MpvEvent, logs: &Mutex<Vec<String>>) -> Option<String> {
    if event.data.is_null() {
        return None;
    }
    // SAFETY: When `event_id == MPV_EVENT_LOG_MESSAGE`, `data` points to `MpvEventLogMessage`.
    let msg = unsafe { &*(event.data.cast::<MpvEventLogMessage>()) };
    if msg.text.is_null() {
        return None;
    }
    // SAFETY: `msg.text` is a NUL-terminated C string valid for the duration of this event.
    let raw_text = unsafe { CStr::from_ptr(msg.text) }.to_string_lossy();
    let redacted = redact_mpv_log_line(&raw_text);
    let mut guard = logs.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= MAX_REDACTED_LOGS {
        let overflow = guard.len() + 1 - MAX_REDACTED_LOGS;
        guard.drain(..overflow);
    }
    guard.push(redacted.clone());
    Some(redacted)
}

fn active_match(cur: Option<PlaybackGen>, active: Option<PlaybackGen>) -> Option<PlaybackGen> {
    match (cur, active) {
        (Some(c), Some(a)) if c == a => Some(c),
        _ => None,
    }
}

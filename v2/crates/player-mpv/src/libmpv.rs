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
use std::time::Duration;

use contracts::common::PlaybackGen;

use crate::{redact_mpv_log_line, MediaEvent, MpvDriver, MpvError, DEFAULT_VOLUME};

/// Shared-library soname loaded at runtime on Linux/Pi targets.
pub const LIBMPV_SONAME: &str = "libmpv.so.2";

/// `mpv_event_id` value indicating no event is pending.
pub const MPV_EVENT_NONE: c_int = 0;

/// `mpv_event_id` value for a formatted log message (`mpv_event_log_message`).
pub const MPV_EVENT_LOG_MESSAGE: c_int = 2;
const MPV_EVENT_SHUTDOWN: c_int = 1;
const MPV_EVENT_START_FILE: c_int = 6;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;
const MPV_END_FILE_REASON_EOF: c_int = 0;
const MPV_END_FILE_REASON_ERROR: c_int = 4;
const MPV_FORMAT_DOUBLE: c_int = 5;

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
    playlist_insert_id: i64,
    playlist_insert_num_entries: c_int,
}

#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[derive(Clone, Copy)]
struct SendMpvHandle(*mut MpvHandle);

// SAFETY: `libmpv` permits calling `mpv_wait_event` on a dedicated event-pump thread while
// commands/properties are issued on the owner thread; shutdown joins the pump before destroy.
unsafe impl Send for SendMpvHandle {}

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

/// Optional `mpv_observe_property` function pointer resolved from `libmpv.so.2`.
pub type ObservePropertyFn = unsafe extern "C" fn(
    ctx: *mut MpvHandle,
    reply_userdata: u64,
    name: *const c_char,
    format: c_int,
) -> c_int;

impl MpvApi {
    /// Default no-op `mpv_observe_property` hook so existing `MpvApi` fakes compile untouched.
    pub fn observe_property(
        &self,
        _ctx: *mut MpvHandle,
        _reply_userdata: u64,
        _name: *const c_char,
        _format: c_int,
    ) -> c_int {
        0
    }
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
    observe_property: Option<ObservePropertyFn>,
    ctx: *mut MpvHandle,
    #[cfg(unix)]
    _lib: Option<DynamicLib>,
    redacted_logs: Vec<String>,
    active_gen: Arc<Mutex<Option<PlaybackGen>>>,
    pending_starts: Arc<Mutex<VecDeque<PlaybackGen>>>,
    pending_from_set_gen: Option<PlaybackGen>,
    pump_stop: Arc<AtomicBool>,
    pump_thread: Option<JoinHandle<()>>,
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
        // SAFETY: Signature matches `mpv_observe_property` in `libmpv/client.h`.
        let observe_property = unsafe { lib.load_symbol::<ObservePropertyFn>("mpv_observe_property") }.ok();
        let mut driver = Self::from_api_with_observe(api, observe_property)?;
        driver._lib = Some(lib);
        Ok(driver)
    }

    /// Constructs a driver from an injected [`MpvApi`] vtable and applies [`PI_INIT_OPTIONS`].
    pub fn from_api(api: MpvApi) -> Result<Self, MpvError> {
        Self::from_api_with_observe(api, None)
    }

    /// Constructs a driver from an injected [`MpvApi`] vtable and an optional `mpv_observe_property` hook.
    pub fn from_api_with_observe(
        api: MpvApi,
        observe_property: Option<ObservePropertyFn>,
    ) -> Result<Self, MpvError> {
        // SAFETY: `api.create` returns an owned `mpv_handle` or null on failure.
        let ctx = unsafe { (api.create)() };
        if ctx.is_null() {
            return Err(MpvError::Driver("mpv_create returned null".to_string()));
        }

        let driver = Self {
            api,
            observe_property,
            ctx,
            #[cfg(unix)]
            _lib: None,
            redacted_logs: Vec::new(),
            active_gen: Arc::new(Mutex::new(None)),
            pending_starts: Arc::new(Mutex::new(VecDeque::new())),
            pending_from_set_gen: None,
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

        let time_pos = to_cstring("time-pos", "property name")?;
        // SAFETY: `driver.ctx` is initialized and `time_pos` is NUL-terminated.
        let obs_rc = match driver.observe_property {
            Some(f) => unsafe { f(driver.ctx, 0, time_pos.as_ptr(), MPV_FORMAT_DOUBLE) },
            None => driver
                .api
                .observe_property(driver.ctx, 0, time_pos.as_ptr(), MPV_FORMAT_DOUBLE),
        };
        if obs_rc < 0 {
            return Err(MpvError::Driver(format!(
                "mpv_observe_property(time-pos) failed with code {obs_rc}"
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

    /// Sets the active playback generation used to fence events from the event pump.
    pub fn set_active_generation(&mut self, gen: PlaybackGen) {
        *self.active_gen.lock().unwrap_or_else(|e| e.into_inner()) = Some(gen);
        self.pending_starts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(gen);
        self.pending_from_set_gen = Some(gen);
    }

    /// Returns the currently active playback generation, if any.
    pub fn active_generation(&self) -> Option<PlaybackGen> {
        *self.active_gen.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Spawns a dedicated event-pump thread forwarding only events matching the active generation.
    pub fn spawn_event_pump(&mut self) -> Result<mpsc::Receiver<MediaEvent>, MpvError> {
        self.shutdown_event_pump();
        self.pump_stop.store(false, Ordering::Release);

        let (tx, rx) = mpsc::channel();
        let api = self.api;
        let handle = SendMpvHandle(self.ctx);
        let active_gen = Arc::clone(&self.active_gen);
        let pending_starts = Arc::clone(&self.pending_starts);
        let stop = Arc::clone(&self.pump_stop);

        let join = thread::Builder::new()
            .name("mpv-event-pump".into())
            .spawn(move || run_event_pump(api, handle, active_gen, pending_starts, stop, tx))
            .map_err(|e| MpvError::Driver(format!("failed to spawn mpv event pump: {e}")))?;
        self.pump_thread = Some(join);
        Ok(rx)
    }

    /// Signals the event-pump thread to stop and joins it if running.
    pub fn shutdown_event_pump(&mut self) {
        self.pump_stop.store(true, Ordering::Release);
        if let Some(handle) = self.pump_thread.take() {
            let _ = handle.join();
        }
    }

    /// Issues `stop` without blocking on teardown and immediately clears the active generation.
    pub fn stop_nonblocking(&mut self) -> Result<(), MpvError> {
        let res = self.send_command(&["stop"]);
        *self.active_gen.lock().unwrap_or_else(|e| e.into_inner()) = None;
        res
    }

    /// Updates the live `audio-device` property without stopping active playback.
    pub fn set_audio_device(&mut self, device: &str) -> Result<(), MpvError> {
        if device.trim().is_empty() {
            return Err(MpvError::InvalidInput("audio device must not be empty"));
        }
        self.set_property_string("audio-device", device)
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
        self.shutdown_event_pump();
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
        let res = self.send_command(&["loadfile", url, "replace"]);
        if res.is_ok() {
            let active = *self.active_gen.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(gen) = active {
                if self.pending_from_set_gen.take() != Some(gen) {
                    self.pending_starts
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push_back(gen);
                }
            }
        }
        res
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

fn run_event_pump(
    api: MpvApi,
    handle: SendMpvHandle,
    active_gen: Arc<Mutex<Option<PlaybackGen>>>,
    pending_starts: Arc<Mutex<VecDeque<PlaybackGen>>>,
    stop: Arc<AtomicBool>,
    tx: mpsc::Sender<MediaEvent>,
) {
    let mut current_file_gen: Option<PlaybackGen> = None;

    while !stop.load(Ordering::Acquire) {
        // SAFETY: `handle.0` remains live until `LibMpvDriver::drop` joins this thread.
        let ev_ptr = unsafe { (api.wait_event)(handle.0, 0.05) };
        if ev_ptr.is_null() {
            thread::sleep(Duration::from_millis(1));
            continue;
        }
        // SAFETY: `ev_ptr` is owned by `libmpv` until the next `wait_event` call.
        let event = unsafe { *ev_ptr };
        if event.event_id == MPV_EVENT_NONE {
            thread::sleep(Duration::from_millis(1));
            continue;
        }
        if event.event_id == MPV_EVENT_SHUTDOWN {
            break;
        }

        if event.event_id == MPV_EVENT_START_FILE {
            current_file_gen = if event.reply_userdata != 0 {
                Some(PlaybackGen(event.reply_userdata))
            } else {
                pending_starts
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front()
            };
            continue;
        }

        let active = *active_gen.lock().unwrap_or_else(|e| e.into_inner());
        let event_gen = if event.reply_userdata == 0 {
            if !matches!(
                event.event_id,
                MPV_EVENT_FILE_LOADED | MPV_EVENT_END_FILE | MPV_EVENT_PROPERTY_CHANGE
            ) {
                continue;
            }
            let attributed = current_file_gen;
            if event.event_id == MPV_EVENT_END_FILE {
                current_file_gen = None;
            }
            let Some(gen) = attributed else {
                continue;
            };
            if gen.0 == 0 || active != Some(gen) {
                continue;
            }
            gen
        } else {
            let Some(gen) = active else {
                continue;
            };
            if event.reply_userdata != gen.0 {
                continue;
            }
            gen
        };

        let Some(media_event) = translate_event(&event, event_gen) else {
            continue;
        };
        if tx.send(media_event).is_err() {
            break;
        }
    }
}

fn translate_event(event: &MpvEvent, gen: PlaybackGen) -> Option<MediaEvent> {
    match event.event_id {
        MPV_EVENT_FILE_LOADED => Some(MediaEvent::StreamReady { gen }),
        MPV_EVENT_PROPERTY_CHANGE if !event.data.is_null() => {
            // SAFETY: For `MPV_EVENT_PROPERTY_CHANGE`, `data` points to `MpvEventProperty`.
            let prop = unsafe { &*(event.data.cast::<MpvEventProperty>()) };
            if prop.name.is_null() || prop.data.is_null() || prop.format != MPV_FORMAT_DOUBLE {
                return None;
            }
            // SAFETY: `prop.name` is a NUL-terminated string valid for this event.
            let name = unsafe { CStr::from_ptr(prop.name) };
            if name.to_bytes() != b"time-pos" {
                return None;
            }
            // SAFETY: `prop.format == MPV_FORMAT_DOUBLE` guarantees `prop.data` points to `f64`.
            let secs = unsafe { *(prop.data.cast::<f64>()) };
            if !secs.is_finite() || secs < 0.0 {
                return None;
            }
            Some(MediaEvent::PositionTick {
                gen,
                position_ms: (secs * 1000.0).round() as u64,
            })
        }
        MPV_EVENT_END_FILE if !event.data.is_null() => {
            // SAFETY: For `MPV_EVENT_END_FILE`, `data` points to `MpvEventEndFile`.
            let end = unsafe { &*(event.data.cast::<MpvEventEndFile>()) };
            match end.reason {
                MPV_END_FILE_REASON_EOF => Some(MediaEvent::Ended { gen }),
                MPV_END_FILE_REASON_ERROR => Some(MediaEvent::Error {
                    gen,
                    message: format!("mpv end-file error (code {})", end.error),
                }),
                _ => None,
            }
        }
        _ => None,
    }
}

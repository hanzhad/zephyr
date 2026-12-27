//! [test-writer] Executable tests for M3b `player-mpv` async `libmpv` event pump,
//! `PlaybackGen` fencing, `stop_nonblocking`, and live `set_audio_device`.
//!
//! Expected public contract in `player_mpv::libmpv` (preserving existing `MpvApi`
//! fields so `libmpv_driver_tests.rs` and `m2_review_fix_tests.rs` remain unchanged):
//!
//! Constants matching `libmpv/client.h`:
//! - `pub const MPV_EVENT_SHUTDOWN: c_int = 1;`
//! - `pub const MPV_EVENT_START_FILE: c_int = 6;`
//! - `pub const MPV_EVENT_END_FILE: c_int = 7;`
//! - `pub const MPV_EVENT_FILE_LOADED: c_int = 8;`
//! - `pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;`
//! - `pub const MPV_FORMAT_DOUBLE: c_int = 5;`
//! - `pub const MPV_END_FILE_REASON_EOF: c_int = 0;`
//! - `pub const MPV_END_FILE_REASON_STOP: c_int = 2;`
//! - `pub const MPV_END_FILE_REASON_QUIT: c_int = 3;`
//! - `pub const MPV_END_FILE_REASON_ERROR: c_int = 4;`
//! - `pub const MPV_END_FILE_REASON_REDIRECT: c_int = 5;`
//!
//! C-ABI structs:
//! - `#[repr(C)] #[derive(Debug, Clone, Copy)] pub struct MpvEventProperty { pub name: *const c_char, pub format: c_int, pub data: *mut c_void }`
//! - `#[repr(C)] #[derive(Debug, Clone, Copy)] pub struct MpvEventEndFile { pub reason: c_int, pub error: c_int, pub playlist_entry_id: i64, pub playlist_insert_id: i64, pub playlist_insert_num_entries: c_int }`
//!
//! Extended pump vtable (loaded via `dlsym` in `open_soname` or injected via `from_api_with_pump`):
//! - `#[derive(Clone, Copy)] pub struct MpvPumpApi`:
//!     - `pub observe_property: unsafe extern "C" fn(ctx: *mut MpvHandle, reply_userdata: u64, name: *const c_char, format: c_int) -> c_int,`
//!     - `pub command_async: unsafe extern "C" fn(ctx: *mut MpvHandle, reply_userdata: u64, args: *const *const c_char) -> c_int,`
//!     - `pub wakeup: unsafe extern "C" fn(ctx: *mut MpvHandle),`
//!
//! Emitted event enum:
//! - `#[derive(Debug, Clone, PartialEq)] pub enum MediaEvent`:
//!     - `FileLoaded { gen: PlaybackGen },`
//!     - `PositionChanged { gen: PlaybackGen, position_sec: f64 },`
//!     - `EndOfFile { gen: PlaybackGen, reason: c_int, error: c_int },`
//!     - `Shutdown,`
//!
//! Methods on `LibMpvDriver`:
//! - `pub fn from_api_with_pump(api: MpvApi, pump_api: MpvPumpApi) -> Result<Self, MpvError>`
//! - `pub fn start_event_pump(&mut self) -> Result<std::sync::mpsc::Receiver<MediaEvent>, MpvError>`
//! - `pub fn stop_event_pump(&mut self)`
//! - `pub fn load_file_for_gen(&mut self, url: &str, gen: PlaybackGen) -> Result<(), MpvError>`
//! - `pub fn stop_nonblocking(&mut self) -> Result<(), MpvError>`
//! - `pub fn set_audio_device(&mut self, device: &str) -> Result<(), MpvError>`
//!
//! Concurrency contract:
//! 1. `start_event_pump()` registers `observe_property("time-pos", MPV_FORMAT_DOUBLE)`.
//! 2. `load_file_for_gen(url, gen)` locks the shared mutex, pushes `gen` into
//!    `pending_starts` and sets `active_gen = Some(gen)`, UNLOCKS the mutex, and
//!    then calls `libmpv` `loadfile`. If `loadfile` returns `Err`, it re-locks
//!    and rolls back that entry so `pending_starts` is not polluted.
//! 3. `MPV_EVENT_START_FILE` pops `pending_starts.pop_front()` into `current_file_gen`.
//! 4. `MPV_EVENT_FILE_LOADED`, `MPV_EVENT_PROPERTY_CHANGE("time-pos")`, and
//!    `MPV_EVENT_END_FILE` tag emitted `MediaEvent`s with `current_file_gen`
//!    (drop if `current_file_gen` is `None` or `!= active_gen`; reset
//!    `current_file_gen = None` on `END_FILE`).
//! 5. Real `libmpv` sends `reply_userdata == 0` on `START_FILE`, `FILE_LOADED`,
//!    and `END_FILE`.
//! 6. `poll_event()` returns `None` without calling `wait_event` while the pump is active.
//! 7. `stop_nonblocking()` uses `command_async(["stop"])`; `set_audio_device(dev)`
//!    sets property `"audio-device"`.

use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

use contracts::common::PlaybackGen;
use player_mpv::libmpv::{
    LibMpvDriver, MediaEvent, MpvApi, MpvEvent, MpvEventEndFile, MpvEventLogMessage,
    MpvEventProperty, MpvHandle, MpvPumpApi, MPV_END_FILE_REASON_EOF, MPV_END_FILE_REASON_STOP,
    MPV_EVENT_END_FILE, MPV_EVENT_FILE_LOADED, MPV_EVENT_LOG_MESSAGE, MPV_EVENT_NONE,
    MPV_EVENT_PROPERTY_CHANGE, MPV_EVENT_START_FILE, MPV_FORMAT_DOUBLE,
};

enum QueuedEvent {
    Log {
        prefix: CString,
        level: CString,
        text: CString,
    },
    StartFile {
        reply_userdata: u64,
    },
    FileLoaded {
        reply_userdata: u64,
    },
    EndFile {
        reply_userdata: u64,
        reason: c_int,
        error: c_int,
    },
    PropertyDouble {
        reply_userdata: u64,
        name: CString,
        value: f64,
    },
}

enum ActivePayload {
    None,
    Log {
        _prefix: CString,
        _level: CString,
        _text: CString,
        msg: Box<MpvEventLogMessage>,
    },
    EndFile {
        end: Box<MpvEventEndFile>,
    },
    PropertyDouble {
        _name: CString,
        value: Box<f64>,
        prop: Box<MpvEventProperty>,
    },
}

struct ActiveEvent {
    _payload: ActivePayload,
    event: MpvEvent,
}

// SAFETY: ActiveEvent is only accessed while holding FAKE_STATE mutex in tests.
unsafe impl Send for ActiveEvent {}

#[derive(Default)]
struct FakeMpvState {
    commands: Vec<Vec<String>>,
    async_commands: Vec<Vec<String>>,
    properties: Vec<(String, String)>,
    observed: Vec<(u64, String, c_int)>,
    wakeup_count: usize,
    pending_events: VecDeque<QueuedEvent>,
    active_event: Option<Box<ActiveEvent>>,
    block_wait_event_when_empty: bool,
    wait_event_entered: bool,
    events_delivered: usize,
    wakeup_requested: bool,
    fail_loadfile_once: bool,
    fail_command_async: bool,
    fail_set_property: bool,
    immediate_start_on_loadfile: Option<u64>,
}

struct FakeHub {
    state: Mutex<FakeMpvState>,
    cv: Condvar,
}

static FAKE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static FAKE_HUB: OnceLock<FakeHub> = OnceLock::new();
static WAIT_CONCURRENCY: AtomicUsize = AtomicUsize::new(0);
static MAX_WAIT_CONCURRENCY: AtomicUsize = AtomicUsize::new(0);
static PUMP_BLOCKING_IN_WAIT: AtomicBool = AtomicBool::new(false);

fn lock_test_guard() -> std::sync::MutexGuard<'static, ()> {
    FAKE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn hub() -> &'static FakeHub {
    FAKE_HUB.get_or_init(|| FakeHub {
        state: Mutex::new(FakeMpvState::default()),
        cv: Condvar::new(),
    })
}

fn reset_state(s: FakeMpvState) {
    let h = hub();
    let mut guard = h.state.lock().unwrap_or_else(|e| e.into_inner());
    *guard = s;
    WAIT_CONCURRENCY.store(0, Ordering::SeqCst);
    MAX_WAIT_CONCURRENCY.store(0, Ordering::SeqCst);
    PUMP_BLOCKING_IN_WAIT.store(false, Ordering::SeqCst);
    h.cv.notify_all();
}

fn push_event(ev: QueuedEvent) {
    let h = hub();
    let mut s = h.state.lock().unwrap_or_else(|e| e.into_inner());
    s.pending_events.push_back(ev);
    h.cv.notify_all();
}

fn collect_args(args: *const *const c_char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = args;
    unsafe {
        while !(*cursor).is_null() {
            out.push(CStr::from_ptr(*cursor).to_string_lossy().into_owned());
            cursor = cursor.add(1);
        }
    }
    out
}

unsafe extern "C" fn fake_create() -> *mut MpvHandle {
    std::ptr::dangling_mut::<MpvHandle>()
}

unsafe extern "C" fn fake_initialize(_ctx: *mut MpvHandle) -> c_int {
    0
}

unsafe extern "C" fn fake_terminate_destroy(_ctx: *mut MpvHandle) {
    let h = hub();
    let mut s = h.state.lock().unwrap_or_else(|e| e.into_inner());
    s.active_event = None;
    s.wakeup_requested = true;
    h.cv.notify_all();
}

unsafe extern "C" fn fake_set_option_string(
    _ctx: *mut MpvHandle,
    _name: *const c_char,
    _data: *const c_char,
) -> c_int {
    0
}

unsafe extern "C" fn fake_command(_ctx: *mut MpvHandle, args: *const *const c_char) -> c_int {
    let collected = collect_args(args);
    let is_loadfile = collected.first().map(String::as_str) == Some("loadfile");

    let wait_target = {
        let h = hub();
        let mut s = h.state.lock().unwrap_or_else(|e| e.into_inner());
        s.commands.push(collected);

        if is_loadfile && s.fail_loadfile_once {
            s.fail_loadfile_once = false;
            return -1;
        }

        if is_loadfile {
            if let Some(reply_ud) = s.immediate_start_on_loadfile.take() {
                let target = s.events_delivered + 2;
                s.pending_events.push_back(QueuedEvent::StartFile {
                    reply_userdata: reply_ud,
                });
                s.pending_events.push_back(QueuedEvent::FileLoaded {
                    reply_userdata: reply_ud,
                });
                h.cv.notify_all();
                Some(target)
            } else {
                None
            }
        } else {
            None
        }
    };

    if let Some(target) = wait_target {
        let h = hub();
        let mut s = h.state.lock().unwrap_or_else(|e| e.into_inner());
        while s.events_delivered < target && !s.wakeup_requested {
            s = h.cv.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }

    0
}

unsafe extern "C" fn fake_command_async(
    _ctx: *mut MpvHandle,
    _reply_userdata: u64,
    args: *const *const c_char,
) -> c_int {
    let collected = collect_args(args);
    let h = hub();
    let mut s = h.state.lock().unwrap_or_else(|e| e.into_inner());
    s.async_commands.push(collected);
    if s.fail_command_async {
        return -2;
    }
    0
}

unsafe extern "C" fn fake_set_property_string(
    _ctx: *mut MpvHandle,
    name: *const c_char,
    data: *const c_char,
) -> c_int {
    let key = CStr::from_ptr(name).to_string_lossy().into_owned();
    let val = CStr::from_ptr(data).to_string_lossy().into_owned();
    let h = hub();
    let mut s = h.state.lock().unwrap_or_else(|e| e.into_inner());
    if s.fail_set_property {
        return -3;
    }
    s.properties.push((key, val));
    0
}

unsafe extern "C" fn fake_request_log_messages(
    _ctx: *mut MpvHandle,
    _min_level: *const c_char,
) -> c_int {
    0
}

unsafe extern "C" fn fake_observe_property(
    _ctx: *mut MpvHandle,
    reply_userdata: u64,
    name: *const c_char,
    format: c_int,
) -> c_int {
    let prop_name = CStr::from_ptr(name).to_string_lossy().into_owned();
    let h = hub();
    let mut s = h.state.lock().unwrap_or_else(|e| e.into_inner());
    s.observed.push((reply_userdata, prop_name, format));
    0
}

unsafe extern "C" fn fake_wakeup(_ctx: *mut MpvHandle) {
    let h = hub();
    let mut s = h.state.lock().unwrap_or_else(|e| e.into_inner());
    s.wakeup_count += 1;
    s.wakeup_requested = true;
    h.cv.notify_all();
}

unsafe extern "C" fn fake_wait_event(_ctx: *mut MpvHandle, timeout: f64) -> *mut MpvEvent {
    let in_flight = WAIT_CONCURRENCY.fetch_add(1, Ordering::SeqCst) + 1;
    let mut prev_max = MAX_WAIT_CONCURRENCY.load(Ordering::SeqCst);
    while in_flight > prev_max {
        match MAX_WAIT_CONCURRENCY.compare_exchange_weak(
            prev_max,
            in_flight,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => break,
            Err(actual) => prev_max = actual,
        }
    }

    let h = hub();
    let mut s = h.state.lock().unwrap_or_else(|e| e.into_inner());
    s.wait_event_entered = true;
    h.cv.notify_all();

    if timeout > 0.0 && s.block_wait_event_when_empty {
        PUMP_BLOCKING_IN_WAIT.store(true, Ordering::SeqCst);
        h.cv.notify_all();
        while s.pending_events.is_empty() && !s.wakeup_requested {
            s = h.cv.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        PUMP_BLOCKING_IN_WAIT.store(false, Ordering::SeqCst);
    }

    let next_ev = if let Some(queued) = s.pending_events.pop_front() {
        s.events_delivered += 1;
        h.cv.notify_all();
        match queued {
            QueuedEvent::Log {
                prefix,
                level,
                text,
            } => {
                let mut msg = Box::new(MpvEventLogMessage {
                    prefix: prefix.as_ptr(),
                    level: level.as_ptr(),
                    text: text.as_ptr(),
                    log_level: 40,
                });
                let data = (&mut *msg as *mut MpvEventLogMessage).cast::<c_void>();
                ActiveEvent {
                    _payload: ActivePayload::Log {
                        _prefix: prefix,
                        _level: level,
                        _text: text,
                        msg,
                    },
                    event: MpvEvent {
                        event_id: MPV_EVENT_LOG_MESSAGE,
                        error: 0,
                        reply_userdata: 0,
                        data,
                    },
                }
            }
            QueuedEvent::StartFile { reply_userdata } => ActiveEvent {
                _payload: ActivePayload::None,
                event: MpvEvent {
                    event_id: MPV_EVENT_START_FILE,
                    error: 0,
                    reply_userdata,
                    data: std::ptr::null_mut(),
                },
            },
            QueuedEvent::FileLoaded { reply_userdata } => ActiveEvent {
                _payload: ActivePayload::None,
                event: MpvEvent {
                    event_id: MPV_EVENT_FILE_LOADED,
                    error: 0,
                    reply_userdata,
                    data: std::ptr::null_mut(),
                },
            },
            QueuedEvent::EndFile {
                reply_userdata,
                reason,
                error,
            } => {
                let mut end = Box::new(MpvEventEndFile {
                    reason,
                    error,
                    playlist_entry_id: 1,
                    playlist_insert_id: 0,
                    playlist_insert_num_entries: 0,
                });
                let data = (&mut *end as *mut MpvEventEndFile).cast::<c_void>();
                ActiveEvent {
                    _payload: ActivePayload::EndFile { end },
                    event: MpvEvent {
                        event_id: MPV_EVENT_END_FILE,
                        error,
                        reply_userdata,
                        data,
                    },
                }
            }
            QueuedEvent::PropertyDouble {
                reply_userdata,
                name,
                value,
            } => {
                let mut val_box = Box::new(value);
                let val_ptr = (&mut *val_box as *mut f64).cast::<c_void>();
                let mut prop = Box::new(MpvEventProperty {
                    name: name.as_ptr(),
                    format: MPV_FORMAT_DOUBLE,
                    data: val_ptr,
                });
                let data = (&mut *prop as *mut MpvEventProperty).cast::<c_void>();
                ActiveEvent {
                    _payload: ActivePayload::PropertyDouble {
                        _name: name,
                        value: val_box,
                        prop,
                    },
                    event: MpvEvent {
                        event_id: MPV_EVENT_PROPERTY_CHANGE,
                        error: 0,
                        reply_userdata,
                        data,
                    },
                }
            }
        }
    } else {
        s.wakeup_requested = false;
        ActiveEvent {
            _payload: ActivePayload::None,
            event: MpvEvent {
                event_id: MPV_EVENT_NONE,
                error: 0,
                reply_userdata: 0,
                data: std::ptr::null_mut(),
            },
        }
    };

    s.active_event = Some(Box::new(next_ev));
    let ptr = &mut s.active_event.as_mut().unwrap().event as *mut MpvEvent;
    drop(s);
    WAIT_CONCURRENCY.fetch_sub(1, Ordering::SeqCst);
    ptr
}

fn fake_api() -> MpvApi {
    MpvApi {
        create: fake_create,
        initialize: fake_initialize,
        terminate_destroy: fake_terminate_destroy,
        set_option_string: fake_set_option_string,
        command: fake_command,
        set_property_string: fake_set_property_string,
        request_log_messages: fake_request_log_messages,
        wait_event: fake_wait_event,
    }
}

fn fake_pump_api() -> MpvPumpApi {
    MpvPumpApi {
        observe_property: fake_observe_property,
        command_async: fake_command_async,
        wakeup: fake_wakeup,
    }
}

#[test]
fn start_event_pump_observes_time_pos_and_emits_position_ticks() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState {
        block_wait_event_when_empty: true,
        ..Default::default()
    });

    let mut driver = LibMpvDriver::from_api_with_pump(fake_api(), fake_pump_api())
        .expect("from_api_with_pump should succeed");
    let rx = driver
        .start_event_pump()
        .expect("start_event_pump should succeed");

    {
        let s = hub().state.lock().unwrap_or_else(|e| e.into_inner());
        assert!(
            s.observed
                .iter()
                .any(|(_, name, fmt)| name == "time-pos" && *fmt == MPV_FORMAT_DOUBLE),
            "start_event_pump must register observe_property(\"time-pos\", MPV_FORMAT_DOUBLE); got {:?}",
            s.observed
        );
    }

    driver
        .load_file_for_gen("https://media.example.invalid/a.m3u8", PlaybackGen(1))
        .expect("load_file_for_gen");

    push_event(QueuedEvent::StartFile { reply_userdata: 0 });
    push_event(QueuedEvent::FileLoaded { reply_userdata: 0 });
    push_event(QueuedEvent::PropertyDouble {
        reply_userdata: 0,
        name: CString::new("time-pos").unwrap(),
        value: 14.75,
    });

    assert_eq!(
        rx.recv().expect("FileLoaded"),
        MediaEvent::FileLoaded {
            gen: PlaybackGen(1)
        }
    );
    assert_eq!(
        rx.recv().expect("PositionChanged"),
        MediaEvent::PositionChanged {
            gen: PlaybackGen(1),
            position_sec: 14.75
        }
    );

    driver.stop_event_pump();
    let s = hub().state.lock().unwrap_or_else(|e| e.into_inner());
    assert!(
        s.wakeup_count >= 1,
        "stop_event_pump must call mpv_wakeup to unblock wait_event"
    );
}

#[test]
fn stale_end_file_with_zero_reply_userdata_never_kills_next_generation() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState {
        block_wait_event_when_empty: true,
        ..Default::default()
    });

    let mut driver = LibMpvDriver::from_api_with_pump(fake_api(), fake_pump_api())
        .expect("from_api_with_pump should succeed");
    let rx = driver
        .start_event_pump()
        .expect("start_event_pump should succeed");

    driver
        .load_file_for_gen("https://media.example.invalid/first.m3u8", PlaybackGen(1))
        .expect("load gen 1");
    push_event(QueuedEvent::StartFile { reply_userdata: 0 });
    push_event(QueuedEvent::FileLoaded { reply_userdata: 0 });

    assert_eq!(
        rx.recv().expect("FileLoaded gen 1"),
        MediaEvent::FileLoaded {
            gen: PlaybackGen(1)
        }
    );

    // Advance to gen 2 BEFORE stale END_FILE (reply_userdata == 0) from gen 1 arrives.
    driver
        .load_file_for_gen("https://media.example.invalid/second.m3u8", PlaybackGen(2))
        .expect("load gen 2");

    push_event(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_STOP,
        error: 0,
    });
    push_event(QueuedEvent::StartFile { reply_userdata: 0 });
    push_event(QueuedEvent::FileLoaded { reply_userdata: 0 });
    push_event(QueuedEvent::PropertyDouble {
        reply_userdata: 0,
        name: CString::new("time-pos").unwrap(),
        value: 2.5,
    });
    push_event(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });

    // Stale END_FILE from gen 1 MUST be dropped; first event received must be FileLoaded(gen 2).
    assert_eq!(
        rx.recv().expect("FileLoaded gen 2"),
        MediaEvent::FileLoaded {
            gen: PlaybackGen(2)
        }
    );
    assert_eq!(
        rx.recv().expect("PositionChanged gen 2"),
        MediaEvent::PositionChanged {
            gen: PlaybackGen(2),
            position_sec: 2.5
        }
    );
    assert_eq!(
        rx.recv().expect("EndOfFile gen 2"),
        MediaEvent::EndOfFile {
            gen: PlaybackGen(2),
            reason: MPV_END_FILE_REASON_EOF,
            error: 0
        }
    );

    driver.stop_event_pump();
}

#[test]
fn failed_load_file_rolls_back_pending_starts_without_polluting_next_load() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState {
        block_wait_event_when_empty: true,
        fail_loadfile_once: true,
        ..Default::default()
    });

    let mut driver = LibMpvDriver::from_api_with_pump(fake_api(), fake_pump_api())
        .expect("from_api_with_pump should succeed");
    let rx = driver
        .start_event_pump()
        .expect("start_event_pump should succeed");

    let err = driver
        .load_file_for_gen("https://bad.example.invalid/fail.m3u8", PlaybackGen(10))
        .expect_err("failed libmpv loadfile must return Err");
    let _ = err;

    driver
        .load_file_for_gen("https://good.example.invalid/ok.m3u8", PlaybackGen(11))
        .expect("second loadfile should succeed");

    push_event(QueuedEvent::StartFile { reply_userdata: 0 });
    push_event(QueuedEvent::FileLoaded { reply_userdata: 0 });

    // If gen 10 was NOT rolled back, START_FILE would pop 10 instead of 11.
    assert_eq!(
        rx.recv().expect("FileLoaded gen 11"),
        MediaEvent::FileLoaded {
            gen: PlaybackGen(11)
        }
    );

    driver.stop_event_pump();
}

#[test]
fn immediate_start_file_during_load_file_finds_pending_gen_without_empty_pop() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState {
        block_wait_event_when_empty: true,
        immediate_start_on_loadfile: Some(0),
        ..Default::default()
    });

    let mut driver = LibMpvDriver::from_api_with_pump(fake_api(), fake_pump_api())
        .expect("from_api_with_pump should succeed");
    let rx = driver
        .start_event_pump()
        .expect("start_event_pump should succeed");

    // fake_command("loadfile") immediately emits START_FILE(0) + FILE_LOADED(0)
    // and waits until the pump thread drains both events BEFORE loadfile returns.
    driver
        .load_file_for_gen("https://fast.example.invalid/instant.m3u8", PlaybackGen(7))
        .expect("load_file_for_gen must push gen BEFORE calling libmpv loadfile");

    assert_eq!(
        rx.recv().expect("FileLoaded gen 7"),
        MediaEvent::FileLoaded {
            gen: PlaybackGen(7)
        }
    );

    driver.stop_event_pump();
}

#[test]
fn events_after_end_file_or_without_start_file_are_dropped() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState {
        block_wait_event_when_empty: true,
        ..Default::default()
    });

    let mut driver = LibMpvDriver::from_api_with_pump(fake_api(), fake_pump_api())
        .expect("from_api_with_pump should succeed");
    let rx = driver
        .start_event_pump()
        .expect("start_event_pump should succeed");

    // Stray events with no active file must all be dropped.
    push_event(QueuedEvent::FileLoaded { reply_userdata: 0 });
    push_event(QueuedEvent::PropertyDouble {
        reply_userdata: 0,
        name: CString::new("time-pos").unwrap(),
        value: 5.0,
    });
    push_event(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });

    driver
        .load_file_for_gen("https://media.example.invalid/one.m3u8", PlaybackGen(1))
        .expect("load gen 1");
    push_event(QueuedEvent::StartFile { reply_userdata: 0 });
    push_event(QueuedEvent::FileLoaded { reply_userdata: 0 });
    push_event(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });

    // Stray events after END_FILE (current_file_gen must be reset to None) must be dropped.
    push_event(QueuedEvent::PropertyDouble {
        reply_userdata: 0,
        name: CString::new("time-pos").unwrap(),
        value: 99.0,
    });
    push_event(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });

    driver
        .load_file_for_gen("https://media.example.invalid/two.m3u8", PlaybackGen(2))
        .expect("load gen 2");
    push_event(QueuedEvent::StartFile { reply_userdata: 0 });
    push_event(QueuedEvent::FileLoaded { reply_userdata: 0 });

    assert_eq!(
        rx.recv().expect("FileLoaded gen 1"),
        MediaEvent::FileLoaded {
            gen: PlaybackGen(1)
        }
    );
    assert_eq!(
        rx.recv().expect("EndOfFile gen 1"),
        MediaEvent::EndOfFile {
            gen: PlaybackGen(1),
            reason: MPV_END_FILE_REASON_EOF,
            error: 0
        }
    );
    assert_eq!(
        rx.recv().expect("FileLoaded gen 2"),
        MediaEvent::FileLoaded {
            gen: PlaybackGen(2)
        }
    );

    driver.stop_event_pump();
}

#[test]
fn poll_event_does_not_race_with_active_event_pump() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState {
        block_wait_event_when_empty: true,
        ..Default::default()
    });

    let mut driver = LibMpvDriver::from_api_with_pump(fake_api(), fake_pump_api())
        .expect("from_api_with_pump should succeed");

    // Before pump starts, poll_event drains log events normally.
    push_event(QueuedEvent::Log {
        prefix: CString::new("cplayer").unwrap(),
        level: CString::new("info").unwrap(),
        text: CString::new("hello pre-pump").unwrap(),
    });
    assert_eq!(driver.poll_event(0.0).as_deref(), Some("hello pre-pump"));

    let _rx = driver
        .start_event_pump()
        .expect("start_event_pump should succeed");

    // Wait deterministically until the pump thread is blocked inside wait_event.
    {
        let h = hub();
        let mut s = h.state.lock().unwrap_or_else(|e| e.into_inner());
        while !PUMP_BLOCKING_IN_WAIT.load(Ordering::SeqCst) {
            s = h.cv.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }

    // While pump is active, poll_event MUST return None without invoking wait_event.
    assert_eq!(driver.poll_event(0.0), None);
    assert_eq!(
        MAX_WAIT_CONCURRENCY.load(Ordering::SeqCst),
        1,
        "poll_event must not call wait_event concurrently with the running pump thread"
    );

    driver.stop_event_pump();
}

#[test]
fn stop_nonblocking_uses_command_async_and_set_audio_device_sets_property() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState::default());

    let mut driver = LibMpvDriver::from_api_with_pump(fake_api(), fake_pump_api())
        .expect("from_api_with_pump should succeed");

    driver
        .stop_nonblocking()
        .expect("stop_nonblocking should succeed");
    driver
        .set_audio_device("alsa/plughw:CARD=Headphones,DEV=0")
        .expect("set_audio_device should succeed");

    {
        let s = hub().state.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(s.async_commands, vec![vec!["stop"]]);
        assert!(
            s.commands.iter().all(|c| c.first().map(String::as_str) != Some("stop")),
            "stop_nonblocking must not call blocking mpv_command([\"stop\"])"
        );
        assert!(s
            .properties
            .iter()
            .any(|(k, v)| k == "audio-device" && v == "alsa/plughw:CARD=Headphones,DEV=0"));
    }

    {
        let mut s = hub().state.lock().unwrap_or_else(|e| e.into_inner());
        s.fail_command_async = true;
        s.fail_set_property = true;
    }

    assert!(driver.stop_nonblocking().is_err());
    assert!(driver.set_audio_device("alsa/null").is_err());
}


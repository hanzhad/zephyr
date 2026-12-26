use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use contracts::common::PlaybackGen;
use player_mpv::libmpv::{
    LibMpvDriver, MpvApi, MpvEvent, MpvHandle, MPV_EVENT_LOG_MESSAGE, MPV_EVENT_NONE,
};
use player_mpv::{MediaEvent, MpvDriver};

const MPV_EVENT_SHUTDOWN: c_int = 1;
const MPV_EVENT_START_FILE: c_int = 6;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

const MPV_END_FILE_REASON_EOF: c_int = 0;
const MPV_END_FILE_REASON_ERROR: c_int = 4;
const MPV_FORMAT_DOUBLE: c_int = 5;

#[derive(Clone)]
enum QueuedEvent {
    Simple {
        event_id: c_int,
        reply_userdata: u64,
    },
    EndFile {
        reply_userdata: u64,
        reason: c_int,
        error: c_int,
    },
    TimePos {
        reply_userdata: u64,
        seconds: f64,
    },
}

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

#[derive(Default)]
struct ReviewFakeState {
    pending_events: VecDeque<QueuedEvent>,
    observed_properties: Vec<(u64, String, c_int)>,
    active_event: Option<Box<ActiveEvent>>,
    fail_next_command: bool,
}

struct ActiveEvent {
    _prop_name: Option<CString>,
    _time_pos: Option<Box<f64>>,
    _end_file: Option<Box<MpvEventEndFile>>,
    _property: Option<Box<MpvEventProperty>>,
    event: MpvEvent,
}

// SAFETY: ActiveEvent is only accessed while holding FAKE_STATE mutex in tests.
unsafe impl Send for ActiveEvent {}

static FAKE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static FAKE_STATE: OnceLock<Mutex<ReviewFakeState>> = OnceLock::new();

fn lock_test_guard() -> std::sync::MutexGuard<'static, ()> {
    FAKE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn state() -> &'static Mutex<ReviewFakeState> {
    FAKE_STATE.get_or_init(|| Mutex::new(ReviewFakeState::default()))
}

fn reset_state(s: ReviewFakeState) {
    *state().lock().unwrap_or_else(|e| e.into_inner()) = s;
}

unsafe extern "C" fn fake_create() -> *mut MpvHandle {
    std::ptr::dangling_mut::<MpvHandle>()
}

unsafe extern "C" fn fake_initialize(_ctx: *mut MpvHandle) -> c_int {
    0
}

unsafe extern "C" fn fake_terminate_destroy(_ctx: *mut MpvHandle) {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.active_event = None;
}

unsafe extern "C" fn fake_set_option_string(
    _ctx: *mut MpvHandle,
    _name: *const c_char,
    _data: *const c_char,
) -> c_int {
    0
}

unsafe extern "C" fn fake_command(_ctx: *mut MpvHandle, _args: *const *const c_char) -> c_int {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    if s.fail_next_command {
        s.fail_next_command = false;
        return -1;
    }
    0
}

unsafe extern "C" fn fake_set_property_string(
    _ctx: *mut MpvHandle,
    _name: *const c_char,
    _data: *const c_char,
) -> c_int {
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
    let prop_name = unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned();
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.observed_properties.push((reply_userdata, prop_name, format));
    0
}

unsafe extern "C" fn fake_wait_event(_ctx: *mut MpvHandle, _timeout: f64) -> *mut MpvEvent {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    let next = s.pending_events.pop_front();
    let active = match next {
        Some(QueuedEvent::Simple {
            event_id,
            reply_userdata,
        }) => ActiveEvent {
            _prop_name: None,
            _time_pos: None,
            _end_file: None,
            _property: None,
            event: MpvEvent {
                event_id,
                error: 0,
                reply_userdata,
                data: std::ptr::null_mut(),
            },
        },
        Some(QueuedEvent::EndFile {
            reply_userdata,
            reason,
            error,
        }) => {
            let mut end_file = Box::new(MpvEventEndFile {
                reason,
                error,
                playlist_entry_id: 1,
                playlist_insert_id: 0,
                playlist_insert_num_entries: 0,
            });
            let data = (&mut *end_file as *mut MpvEventEndFile).cast::<c_void>();
            ActiveEvent {
                _prop_name: None,
                _time_pos: None,
                _end_file: Some(end_file),
                _property: None,
                event: MpvEvent {
                    event_id: MPV_EVENT_END_FILE,
                    error: 0,
                    reply_userdata,
                    data,
                },
            }
        }
        Some(QueuedEvent::TimePos {
            reply_userdata,
            seconds,
        }) => {
            let prop_name = CString::new("time-pos").unwrap();
            let mut time_pos = Box::new(seconds);
            let mut property = Box::new(MpvEventProperty {
                name: prop_name.as_ptr(),
                format: MPV_FORMAT_DOUBLE,
                data: (&mut *time_pos as *mut f64).cast::<c_void>(),
            });
            let data = (&mut *property as *mut MpvEventProperty).cast::<c_void>();
            ActiveEvent {
                _prop_name: Some(prop_name),
                _time_pos: Some(time_pos),
                _end_file: None,
                _property: Some(property),
                event: MpvEvent {
                    event_id: MPV_EVENT_PROPERTY_CHANGE,
                    error: 0,
                    reply_userdata,
                    data,
                },
            }
        }
        None => ActiveEvent {
            _prop_name: None,
            _time_pos: None,
            _end_file: None,
            _property: None,
            event: MpvEvent {
                event_id: MPV_EVENT_NONE,
                error: 0,
                reply_userdata: 0,
                data: std::ptr::null_mut(),
            },
        },
    };
    s.active_event = Some(Box::new(active));
    let ptr = &mut s.active_event.as_mut().unwrap().event as *mut MpvEvent;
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

fn drain_events(driver: &mut LibMpvDriver) -> Vec<MediaEvent> {
    let rx = driver
        .spawn_event_pump()
        .expect("spawn_event_pump should succeed");
    let mut events = Vec::new();
    while let Ok(ev) = rx.recv_timeout(Duration::from_secs(2)) {
        events.push(ev);
    }
    driver.shutdown_event_pump();
    events
}

#[test]
fn stale_untagged_end_file_after_gen_switch_does_not_kill_new_gen() {
    let _guard = lock_test_guard();
    let mut initial = ReviewFakeState::default();
    // Gen 1 starts, then emits stale FILE_LOADED, TimePos, and END_FILE after gen 2 is active.
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_START_FILE,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::TimePos {
        reply_userdata: 0,
        seconds: 1.5,
    });
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });
    // Gen 2 starts and plays cleanly through FILE_LOADED -> END_FILE.
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_START_FILE,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_SHUTDOWN,
        reply_userdata: 0,
    });
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    driver.set_active_generation(PlaybackGen(1));
    driver
        .load_file("https://stream.example.invalid/old.m3u8")
        .expect("load_file gen 1");
    driver.set_active_generation(PlaybackGen(2));
    driver
        .load_file("https://stream.example.invalid/new.m3u8")
        .expect("load_file gen 2");

    let events = drain_events(&mut driver);
    assert_eq!(
        events,
        vec![
            MediaEvent::StreamReady {
                gen: PlaybackGen(2),
            },
            MediaEvent::Ended {
                gen: PlaybackGen(2),
            },
        ],
        "stale gen 1 untagged END_FILE must not kill gen 2; got {events:?}"
    );
}

#[test]
fn untagged_start_file_loaded_end_file_emits_with_active_gen() {
    let _guard = lock_test_guard();
    let mut initial = ReviewFakeState::default();
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_LOG_MESSAGE,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_START_FILE,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::TimePos {
        reply_userdata: 0,
        seconds: 12.345,
    });
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });
    // Start a second file for the same active gen to verify END_FILE clears current_file_gen
    // and ERROR end-file also maps cleanly after a new START_FILE.
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_ERROR,
        error: -13,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_START_FILE,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_ERROR,
        error: -22,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_SHUTDOWN,
        reply_userdata: 0,
    });
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api_with_observe(fake_api(), Some(fake_observe_property))
        .expect("from_api_with_observe should succeed");
    {
        let s = state().lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(
            s.observed_properties,
            vec![(0, "time-pos".to_string(), MPV_FORMAT_DOUBLE)],
            "expected init to observe time-pos"
        );
    }

    driver.set_active_generation(PlaybackGen(9));
    driver
        .load_file("https://stream.example.invalid/live.m3u8")
        .expect("load_file 1");
    driver
        .load_file("https://stream.example.invalid/live2.m3u8")
        .expect("load_file 2");

    let events = drain_events(&mut driver);
    assert_eq!(
        events.len(),
        4,
        "expected StreamReady, PositionTick, Ended, Error (orphan END_FILE dropped), got {events:?}"
    );
    assert_eq!(
        events[0],
        MediaEvent::StreamReady {
            gen: PlaybackGen(9),
        }
    );
    assert_eq!(
        events[1],
        MediaEvent::PositionTick {
            gen: PlaybackGen(9),
            position_ms: 12_345,
        }
    );
    assert_eq!(
        events[2],
        MediaEvent::Ended {
            gen: PlaybackGen(9),
        }
    );
    assert!(matches!(
        &events[3],
        MediaEvent::Error {
            gen: PlaybackGen(9),
            message,
        } if message.contains("-22")
    ));
}

#[test]
fn stale_nonzero_userdata_is_dropped_while_zero_and_matching_deliver() {
    let _guard = lock_test_guard();
    let mut initial = ReviewFakeState::default();
    // Stale older and newer non-zero reply_userdata values must be dropped.
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 4,
    });
    initial.pending_events.push_back(QueuedEvent::TimePos {
        reply_userdata: 4,
        seconds: 1.0,
    });
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 6,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });
    // Untagged (0) after START_FILE and matching (5) lifecycle events must deliver with gen 5.
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_START_FILE,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::TimePos {
        reply_userdata: 5,
        seconds: 7.5,
    });
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_SHUTDOWN,
        reply_userdata: 0,
    });
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    driver.set_active_generation(PlaybackGen(5));
    driver
        .load_file("https://stream.example.invalid/live.m3u8")
        .expect("load_file");

    let events = drain_events(&mut driver);
    assert_eq!(
        events,
        vec![
            MediaEvent::StreamReady {
                gen: PlaybackGen(5),
            },
            MediaEvent::PositionTick {
                gen: PlaybackGen(5),
                position_ms: 7_500,
            },
            MediaEvent::Ended {
                gen: PlaybackGen(5),
            },
        ]
    );
}

#[test]
fn zero_userdata_lifecycle_events_are_dropped_when_active_gen_is_zero() {
    let _guard = lock_test_guard();
    let mut initial = ReviewFakeState::default();
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_START_FILE,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::TimePos {
        reply_userdata: 0,
        seconds: 3.0,
    });
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_SHUTDOWN,
        reply_userdata: 0,
    });
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    driver.set_active_generation(PlaybackGen(0));
    driver
        .load_file("https://stream.example.invalid/live.m3u8")
        .expect("load_file");

    let events = drain_events(&mut driver);
    assert!(
        events.is_empty(),
        "zero-userdata lifecycle events must be dropped when active_gen is 0, got {events:?}"
    );
}

#[test]
fn set_active_generation_without_load_file_does_not_shift_start_file_attribution() {
    let _guard = lock_test_guard();
    let mut initial = ReviewFakeState::default();
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_START_FILE,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_SHUTDOWN,
        reply_userdata: 0,
    });
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    // Gen 1 sets active generation without calling load_file.
    driver.set_active_generation(PlaybackGen(1));
    // Gen 2 actually loads a file; START_FILE must attribute to gen 2, not gen 1.
    driver.set_active_generation(PlaybackGen(2));
    driver
        .load_file("https://stream.example.invalid/gen2.m3u8")
        .expect("load_file gen 2");

    let events = drain_events(&mut driver);
    assert_eq!(
        events,
        vec![MediaEvent::StreamReady {
            gen: PlaybackGen(2),
        }],
        "set_active_generation without load_file must not shift START_FILE attribution; got {events:?}"
    );
}

#[test]
fn failed_load_file_and_stop_do_not_leave_stale_pending_starts() {
    let _guard = lock_test_guard();
    let mut initial = ReviewFakeState::default();
    initial.fail_next_command = true;
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_START_FILE,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_SHUTDOWN,
        reply_userdata: 0,
    });
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    driver.set_active_generation(PlaybackGen(1));
    assert!(
        driver
            .load_file("https://stream.example.invalid/fail.m3u8")
            .is_err(),
        "failing load_file should return Err"
    );
    driver.set_active_generation(PlaybackGen(2));
    driver
        .load_file("https://stream.example.invalid/ok.m3u8")
        .expect("load_file gen 2");

    let events = drain_events(&mut driver);
    assert_eq!(
        events,
        vec![MediaEvent::StreamReady {
            gen: PlaybackGen(2),
        }],
        "failed load_file must not leave stale pending_starts entry; got {events:?}"
    );

    // Also verify stop_nonblocking and set_active_generation(0) clear stale pending_starts.
    let mut second = ReviewFakeState::default();
    second.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_START_FILE,
        reply_userdata: 0,
    });
    second.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 0,
    });
    second.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_SHUTDOWN,
        reply_userdata: 0,
    });
    reset_state(second);

    driver.set_active_generation(PlaybackGen(3));
    driver
        .load_file("https://stream.example.invalid/stale.m3u8")
        .expect("load_file gen 3");
    driver
        .stop_nonblocking()
        .expect("stop_nonblocking should succeed");
    driver.set_active_generation(PlaybackGen(0));
    driver.set_active_generation(PlaybackGen(4));
    driver
        .load_file("https://stream.example.invalid/gen4.m3u8")
        .expect("load_file gen 4");

    let events = drain_events(&mut driver);
    assert_eq!(
        events,
        vec![MediaEvent::StreamReady {
            gen: PlaybackGen(4),
        }],
        "stop_nonblocking / gen 0 must clear stale pending_starts; got {events:?}"
    );
}

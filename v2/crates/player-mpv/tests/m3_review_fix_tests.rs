use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use contracts::common::PlaybackGen;
use player_mpv::libmpv::{
    LibMpvDriver, MpvApi, MpvEvent, MpvHandle, MPV_EVENT_LOG_MESSAGE, MPV_EVENT_NONE,
};
use player_mpv::{MediaEvent, MpvDriver};

const MPV_EVENT_SHUTDOWN: c_int = 1;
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
    active_event: Option<Box<ActiveEvent>>,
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
fn untagged_zero_userdata_lifecycle_events_map_to_active_gen() {
    let _guard = lock_test_guard();
    let mut initial = ReviewFakeState::default();
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_LOG_MESSAGE,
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
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 0,
        reason: MPV_END_FILE_REASON_ERROR,
        error: -13,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_SHUTDOWN,
        reply_userdata: 0,
    });
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    driver.set_active_generation(PlaybackGen(9));
    driver
        .load_file("https://stream.example.invalid/live.m3u8")
        .expect("load_file");

    let events = drain_events(&mut driver);
    assert_eq!(
        events.len(),
        4,
        "expected all four untagged lifecycle events tagged with active gen 9, got {events:?}"
    );
    assert_eq!(
        events[0],
        MediaEvent::StreamReady {
            gen: PlaybackGen(9)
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
            gen: PlaybackGen(9)
        }
    );
    assert!(matches!(
        &events[3],
        MediaEvent::Error {
            gen: PlaybackGen(9),
            message,
        } if message.contains("-13")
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
    // Untagged (0) and matching (5) lifecycle events must be delivered with gen 5.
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
                gen: PlaybackGen(5)
            },
            MediaEvent::PositionTick {
                gen: PlaybackGen(5),
                position_ms: 7_500,
            },
            MediaEvent::Ended {
                gen: PlaybackGen(5)
            },
        ]
    );
}

#[test]
fn zero_userdata_lifecycle_events_are_dropped_when_active_gen_is_zero() {
    let _guard = lock_test_guard();
    let mut initial = ReviewFakeState::default();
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

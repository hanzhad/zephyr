use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::{Mutex, OnceLock};

use player_mpv::libmpv::{
    LibMpvDriver, MpvApi, MpvEvent, MpvEventLogMessage, MpvHandle, MPV_EVENT_LOG_MESSAGE,
    MPV_EVENT_NONE,
};

const MPV_EVENT_START_FILE: c_int = 6;
const EXPECTED_MAX_REDACTED_LOGS: usize = 256;

#[derive(Default)]
struct ReviewFixFakeState {
    pending_events: VecDeque<(c_int, CString, CString, CString)>,
    active_event: Option<Box<ActiveEvent>>,
    wait_event_calls: usize,
}

struct ActiveEvent {
    _prefix: CString,
    _level: CString,
    _text: CString,
    _log_msg: Box<MpvEventLogMessage>,
    event: MpvEvent,
}

// SAFETY: ActiveEvent is only accessed while holding FAKE_STATE mutex in tests.
unsafe impl Send for ActiveEvent {}

static FAKE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static FAKE_STATE: OnceLock<Mutex<ReviewFixFakeState>> = OnceLock::new();

fn lock_test_guard() -> std::sync::MutexGuard<'static, ()> {
    FAKE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn state() -> &'static Mutex<ReviewFixFakeState> {
    FAKE_STATE.get_or_init(|| Mutex::new(ReviewFixFakeState::default()))
}

fn reset_state(s: ReviewFixFakeState) {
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
    s.wait_event_calls += 1;
    if let Some((event_id, prefix, level, text)) = s.pending_events.pop_front() {
        let mut log_msg = Box::new(MpvEventLogMessage {
            prefix: prefix.as_ptr(),
            level: level.as_ptr(),
            text: text.as_ptr(),
            log_level: 40,
        });
        let data = if event_id == MPV_EVENT_LOG_MESSAGE {
            (&mut *log_msg as *mut MpvEventLogMessage).cast::<c_void>()
        } else {
            std::ptr::null_mut()
        };
        s.active_event = Some(Box::new(ActiveEvent {
            _prefix: prefix,
            _level: level,
            _text: text,
            _log_msg: log_msg,
            event: MpvEvent {
                event_id,
                error: 0,
                reply_userdata: 0,
                data,
            },
        }));
        let active = s.active_event.as_mut().unwrap();
        &mut active.event as *mut MpvEvent
    } else {
        s.active_event = Some(Box::new(ActiveEvent {
            _prefix: CString::new("").unwrap(),
            _level: CString::new("").unwrap(),
            _text: CString::new("").unwrap(),
            _log_msg: Box::new(MpvEventLogMessage {
                prefix: std::ptr::null(),
                level: std::ptr::null(),
                text: std::ptr::null(),
                log_level: 0,
            }),
            event: MpvEvent {
                event_id: MPV_EVENT_NONE,
                error: 0,
                reply_userdata: 0,
                data: std::ptr::null_mut(),
            },
        }));
        let active = s.active_event.as_mut().unwrap();
        &mut active.event as *mut MpvEvent
    }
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

#[test]
fn poll_event_drains_non_log_events_before_log_message() {
    let _guard = lock_test_guard();
    let mut initial = ReviewFixFakeState::default();
    initial.pending_events.push_back((
        MPV_EVENT_START_FILE,
        CString::new("").unwrap(),
        CString::new("").unwrap(),
        CString::new("").unwrap(),
    ));
    initial.pending_events.push_back((
        MPV_EVENT_LOG_MESSAGE,
        CString::new("cplayer").unwrap(),
        CString::new("info").unwrap(),
        CString::new("Opening https://cdn.example.invalid/live.m3u8?token=SECRET_DRAIN_CANARY")
            .unwrap(),
    ));
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    let first = driver.poll_event(0.0);
    let msg = first.expect("poll_event must drain START_FILE and return the queued LOG_MESSAGE");
    assert!(
        !msg.contains("SECRET_DRAIN_CANARY"),
        "secret canary leaked in drained log message: {msg}"
    );
    assert!(
        msg.contains("https://cdn.example.invalid/live.m3u8"),
        "expected sanitized stream URL to remain: {msg}"
    );
    assert_eq!(driver.poll_event(0.0), None);
    assert_eq!(driver.redacted_logs().len(), 1);
}

#[test]
fn redacted_logs_is_bounded_and_drops_oldest_entries() {
    let _guard = lock_test_guard();
    let total = EXPECTED_MAX_REDACTED_LOGS + 25;
    let mut initial = ReviewFixFakeState::default();
    for i in 0..total {
        initial.pending_events.push_back((
            MPV_EVENT_LOG_MESSAGE,
            CString::new("cplayer").unwrap(),
            CString::new("info").unwrap(),
            CString::new(format!("line-{i} token=BOUND_CANARY_{i}")).unwrap(),
        ));
    }
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    let mut seen = Vec::new();
    while let Some(msg) = driver.poll_event(0.0) {
        seen.push(msg);
    }

    assert_eq!(seen.len(), total);
    let logs = driver.redacted_logs();
    assert_eq!(
        logs.len(),
        EXPECTED_MAX_REDACTED_LOGS,
        "redacted_logs must be capped at {EXPECTED_MAX_REDACTED_LOGS}"
    );
    assert!(
        logs.iter().all(|l| !l.contains("BOUND_CANARY_")),
        "secret canary leaked in bounded redacted_logs"
    );
    let first_retained = total - EXPECTED_MAX_REDACTED_LOGS;
    assert!(
        logs[0].starts_with(&format!("line-{first_retained} ")),
        "expected oldest retained line to be line-{first_retained}, got: {}",
        logs[0]
    );
    assert!(
        logs[EXPECTED_MAX_REDACTED_LOGS - 1].starts_with(&format!("line-{} ", total - 1)),
        "expected newest retained line to be line-{}, got: {}",
        total - 1,
        logs[EXPECTED_MAX_REDACTED_LOGS - 1]
    );
}
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::{Mutex, OnceLock};

use player_mpv::libmpv::{
    LibMpvDriver, MediaEvent, MpvApi, MpvEvent, MpvEventLogMessage, MpvHandle, MpvPumpApi,
    MPV_EVENT_LOG_MESSAGE, MPV_EVENT_NONE, MPV_EVENT_SHUTDOWN,
};

enum QueuedEvent {
    Log {
        prefix: CString,
        level: CString,
        text: CString,
    },
    Shutdown,
}

struct ActiveEvent {
    _prefix: Option<CString>,
    _level: Option<CString>,
    _text: Option<CString>,
    _log_msg: Option<Box<MpvEventLogMessage>>,
    event: MpvEvent,
}

// SAFETY: ActiveEvent is only accessed while holding STATE mutex in tests.
unsafe impl Send for ActiveEvent {}

#[derive(Default)]
struct FakeReviewState {
    pending_events: VecDeque<QueuedEvent>,
    observed_properties: Vec<String>,
    active_event: Option<Box<ActiveEvent>>,
    none_event: Option<Box<MpvEvent>>,
}

// SAFETY: MpvEvent pointer is only accessed while holding STATE mutex in tests.
unsafe impl Send for FakeReviewState {}

static TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static STATE: OnceLock<Mutex<FakeReviewState>> = OnceLock::new();

fn lock_test_guard() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn state() -> &'static Mutex<FakeReviewState> {
    STATE.get_or_init(|| Mutex::new(FakeReviewState::default()))
}

fn reset_state(s: FakeReviewState) {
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
    match s.pending_events.pop_front() {
        Some(QueuedEvent::Log {
            prefix,
            level,
            text,
        }) => {
            let mut log_msg = Box::new(MpvEventLogMessage {
                prefix: prefix.as_ptr(),
                level: level.as_ptr(),
                text: text.as_ptr(),
                log_level: 40,
            });
            let data = (&mut *log_msg as *mut MpvEventLogMessage).cast::<c_void>();
            let mut active = Box::new(ActiveEvent {
                _prefix: Some(prefix),
                _level: Some(level),
                _text: Some(text),
                _log_msg: Some(log_msg),
                event: MpvEvent {
                    event_id: MPV_EVENT_LOG_MESSAGE,
                    error: 0,
                    reply_userdata: 0,
                    data,
                },
            });
            let ptr = &mut active.event as *mut MpvEvent;
            s.active_event = Some(active);
            ptr
        }
        Some(QueuedEvent::Shutdown) => {
            let mut active = Box::new(ActiveEvent {
                _prefix: None,
                _level: None,
                _text: None,
                _log_msg: None,
                event: MpvEvent {
                    event_id: MPV_EVENT_SHUTDOWN,
                    error: 0,
                    reply_userdata: 0,
                    data: std::ptr::null_mut(),
                },
            });
            let ptr = &mut active.event as *mut MpvEvent;
            s.active_event = Some(active);
            ptr
        }
        None => {
            let ev = s.none_event.get_or_insert_with(|| {
                Box::new(MpvEvent {
                    event_id: MPV_EVENT_NONE,
                    error: 0,
                    reply_userdata: 0,
                    data: std::ptr::null_mut(),
                })
            });
            ev.as_mut() as *mut MpvEvent
        }
    }
}

unsafe extern "C" fn fake_observe_property(
    _ctx: *mut MpvHandle,
    _reply_userdata: u64,
    name: *const c_char,
    _format: c_int,
) -> c_int {
    let prop = CStr::from_ptr(name).to_string_lossy().into_owned();
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.observed_properties.push(prop);
    0
}

unsafe extern "C" fn fake_command_async(
    _ctx: *mut MpvHandle,
    _reply_userdata: u64,
    _args: *const *const c_char,
) -> c_int {
    0
}

unsafe extern "C" fn fake_wakeup(_ctx: *mut MpvHandle) {}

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
fn pump_records_and_redacts_mpv_event_log_message() {
    let _guard = lock_test_guard();
    let mut initial = FakeReviewState::default();
    initial.pending_events.push_back(QueuedEvent::Log {
        prefix: CString::new("cplayer").unwrap(),
        level: CString::new("info").unwrap(),
        text: CString::new(
            "Opening https://cdn.example.invalid/live.m3u8?token=PUMP_TOK_CANARY&sig=PUMP_SIG_CANARY Authorization: Bearer PUMP_AUTH_CANARY",
        )
        .unwrap(),
    });
    initial.pending_events.push_back(QueuedEvent::Shutdown);
    reset_state(initial);

    let mut driver =
        LibMpvDriver::from_api_with_pump(fake_api(), fake_pump_api()).expect("driver init");
    let rx = driver.start_event_pump().expect("start_event_pump");

    let ev = rx.recv().expect("expected Shutdown event from pump");
    assert_eq!(ev, MediaEvent::Shutdown);
    driver.stop_event_pump();

    let logs = driver.redacted_logs();
    assert_eq!(logs.len(), 1, "expected 1 redacted log line, got {logs:?}");
    assert!(
        logs[0].contains("https://cdn.example.invalid/live.m3u8"),
        "expected sanitized stream URL to remain in {logs:?}"
    );
    for canary in [
        "PUMP_TOK_CANARY",
        "PUMP_SIG_CANARY",
        "PUMP_AUTH_CANARY",
        "?token=",
        "?sig=",
    ] {
        assert!(
            !logs[0].contains(canary),
            "secret canary '{canary}' leaked via pump log: {}",
            logs[0]
        );
    }
}

#[test]
fn restart_event_pump_observes_time_pos_only_once() {
    let _guard = lock_test_guard();
    reset_state(FakeReviewState::default());

    let mut driver =
        LibMpvDriver::from_api_with_pump(fake_api(), fake_pump_api()).expect("driver init");

    let _rx1 = driver.start_event_pump().expect("first start_event_pump");
    driver.stop_event_pump();

    {
        let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
        s.pending_events.push_back(QueuedEvent::Shutdown);
    }

    let rx2 = driver.start_event_pump().expect("second start_event_pump");
    assert_eq!(
        rx2.recv().expect("expected Shutdown on second pump run"),
        MediaEvent::Shutdown
    );
    driver.stop_event_pump();

    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    let time_pos_count = s
        .observed_properties
        .iter()
        .filter(|p| p.as_str() == "time-pos")
        .count();
    assert_eq!(
        time_pos_count, 1,
        "time-pos must be observed strictly once across stop/start cycles; observed={:?}",
        s.observed_properties
    );
}

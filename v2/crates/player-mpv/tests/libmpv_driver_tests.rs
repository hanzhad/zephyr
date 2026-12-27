use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::{Mutex, OnceLock};

use player_mpv::libmpv::{
    LibMpvDriver, MpvApi, MpvEvent, MpvEventLogMessage, MpvHandle, LIBMPV_SONAME,
    MPV_EVENT_LOG_MESSAGE, PI_INIT_OPTIONS,
};
use player_mpv::{DrmScheme, MpvDriver, MpvError, MpvPlayer, PlaybackState, StreamSpec};

#[derive(Default)]
struct FakeMpvState {
    options: Vec<(String, String)>,
    commands: Vec<Vec<String>>,
    properties: Vec<(String, String)>,
    log_level_requested: Option<String>,
    initialized: bool,
    destroyed: bool,
    fail_option_on: Option<String>,
    pending_events: VecDeque<(c_int, CString, CString, CString)>,
    active_event: Option<Box<ActiveEvent>>,
}

struct ActiveEvent {
    _prefix: CString,
    _level: CString,
    _text: CString,
    log_msg: Box<MpvEventLogMessage>,
    event: MpvEvent,
}

// SAFETY: ActiveEvent is only accessed while holding FAKE_STATE mutex in tests.
unsafe impl Send for ActiveEvent {}

static FAKE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static FAKE_STATE: OnceLock<Mutex<FakeMpvState>> = OnceLock::new();

fn lock_test_guard() -> std::sync::MutexGuard<'static, ()> {
    FAKE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn state() -> &'static Mutex<FakeMpvState> {
    FAKE_STATE.get_or_init(|| Mutex::new(FakeMpvState::default()))
}

fn reset_state(s: FakeMpvState) {
    *state().lock().unwrap_or_else(|e| e.into_inner()) = s;
}

unsafe extern "C" fn fake_create() -> *mut MpvHandle {
    std::ptr::dangling_mut::<MpvHandle>()
}

unsafe extern "C" fn fake_initialize(_ctx: *mut MpvHandle) -> c_int {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.initialized = true;
    0
}

unsafe extern "C" fn fake_terminate_destroy(_ctx: *mut MpvHandle) {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.destroyed = true;
    s.active_event = None;
}

unsafe extern "C" fn fake_set_option_string(
    _ctx: *mut MpvHandle,
    name: *const c_char,
    data: *const c_char,
) -> c_int {
    let key = CStr::from_ptr(name).to_string_lossy().into_owned();
    let val = CStr::from_ptr(data).to_string_lossy().into_owned();
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    if s.fail_option_on.as_deref() == Some(key.as_str()) {
        return -1;
    }
    s.options.push((key, val));
    0
}

unsafe extern "C" fn fake_command(_ctx: *mut MpvHandle, args: *const *const c_char) -> c_int {
    let mut collected = Vec::new();
    let mut cursor = args;
    while !(*cursor).is_null() {
        collected.push(CStr::from_ptr(*cursor).to_string_lossy().into_owned());
        cursor = cursor.add(1);
    }
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.commands.push(collected);
    0
}

unsafe extern "C" fn fake_set_property_string(
    _ctx: *mut MpvHandle,
    name: *const c_char,
    data: *const c_char,
) -> c_int {
    let key = CStr::from_ptr(name).to_string_lossy().into_owned();
    let val = CStr::from_ptr(data).to_string_lossy().into_owned();
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.properties.push((key, val));
    0
}

unsafe extern "C" fn fake_request_log_messages(
    _ctx: *mut MpvHandle,
    min_level: *const c_char,
) -> c_int {
    let lvl = CStr::from_ptr(min_level).to_string_lossy().into_owned();
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    s.log_level_requested = Some(lvl);
    0
}

unsafe extern "C" fn fake_wait_event(_ctx: *mut MpvHandle, _timeout: f64) -> *mut MpvEvent {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    if let Some((event_id, prefix, level, text)) = s.pending_events.pop_front() {
        let mut log_msg = Box::new(MpvEventLogMessage {
            prefix: prefix.as_ptr(),
            level: level.as_ptr(),
            text: text.as_ptr(),
            log_level: 40,
        });
        let data = (&mut *log_msg as *mut MpvEventLogMessage).cast::<c_void>();
        s.active_event = Some(Box::new(ActiveEvent {
            _prefix: prefix,
            _level: level,
            _text: text,
            log_msg,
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
            log_msg: Box::new(MpvEventLogMessage {
                prefix: std::ptr::null(),
                level: std::ptr::null(),
                text: std::ptr::null(),
                log_level: 0,
            }),
            event: MpvEvent {
                event_id: 0,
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
fn init_applies_all_pi_safe_options_via_injected_mpv_api_vtable() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState::default());

    assert_eq!(LIBMPV_SONAME, "libmpv.so.2");

    let driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    {
        let s = state().lock().unwrap_or_else(|e| e.into_inner());
        assert!(s.initialized, "mpv_initialize must be called");
        assert!(
            s.log_level_requested.is_some(),
            "mpv_request_log_messages must be called"
        );

        let expected = [
            ("demuxer-max-bytes", "33554432"),
            ("ao", "alsa"),
            ("audio-device", "alsa/plughw:vc4hdmi"),
            ("ytdl", "no"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("idle", "yes"),
        ];
        assert!(
            !PI_INIT_OPTIONS.iter().any(|(k, _)| *k == "softvol"),
            "softvol was removed in libmpv.so.2.5 / mpv 0.40"
        );
        assert_eq!(PI_INIT_OPTIONS, expected.as_slice());
        for (k, v) in expected {
            assert!(
                s.options.iter().any(|(ok, ov)| ok == k && ov == v),
                "missing expected Pi option {k}={v}; got {:?}",
                s.options
            );
        }
    }

    drop(driver);
    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    assert!(s.destroyed, "mpv_terminate_destroy must be called on drop");
}

#[test]
fn init_cleans_up_handle_when_option_fails() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState {
        fail_option_on: Some("audio-device".to_string()),
        ..Default::default()
    });

    let err = LibMpvDriver::from_api(fake_api())
        .expect_err("from_api must fail when set_option_string fails");
    assert!(matches!(err, MpvError::Driver(_)));

    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    assert!(
        !s.initialized,
        "mpv_initialize must not run after option failure"
    );
    assert!(
        s.destroyed,
        "handle must be destroyed when initialization fails"
    );
}

#[test]
fn driver_commands_dispatch_through_mpv_api_vtable() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState::default());

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    driver
        .load_file("https://media.example.invalid/live.m3u8")
        .expect("load_file");
    driver.set_paused(true).expect("pause");
    driver.seek_ms(12_500).expect("seek");
    driver.set_volume(150).expect("volume clamp");
    driver.set_muted(true).expect("mute");
    driver.stop().expect("stop");
    driver.release_video_handle().expect("release_video_handle");

    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(
        s.commands,
        vec![
            vec!["loadfile", "https://media.example.invalid/live.m3u8", "replace"],
            vec!["seek", "12.500", "absolute"],
            vec!["stop"],
        ]
    );
    assert!(s
        .properties
        .iter()
        .any(|(k, v)| k == "pause" && v == "yes"));
    assert!(s
        .properties
        .iter()
        .any(|(k, v)| k == "volume" && v == "100"));
    assert!(s
        .properties
        .iter()
        .any(|(k, v)| k == "mute" && v == "yes"));
}

#[test]
fn load_stream_fails_fast_on_widevine_without_calling_libmpv_load() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState::default());

    let driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    let mut player = MpvPlayer::new(driver);
    let spec = StreamSpec::new(
        "https://drm.example.invalid/movie.mpd",
        DrmScheme::Widevine,
    );

    let err = player
        .load_stream(&spec, 7)
        .expect_err("Widevine stream must fail fast with DrmUnsupported");

    assert_eq!(err, MpvError::DrmUnsupported(DrmScheme::Widevine));
    assert_eq!(player.state(), PlaybackState::Idle);
    assert_eq!(player.generation(), 0);

    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    assert!(
        s.commands.is_empty(),
        "Widevine fail-fast must not dispatch any libmpv commands; got {:?}",
        s.commands
    );
    assert!(
        s.properties.is_empty(),
        "Widevine fail-fast must not mutate any libmpv properties; got {:?}",
        s.properties
    );
    assert!(
        s.commands.iter().all(|cmd| cmd.first().map(String::as_str) != Some("loadfile")),
        "Widevine fail-fast must never call libmpv loadfile; got {:?}",
        s.commands
    );
}

#[test]
fn load_stream_accepts_unencrypted_stream_and_sets_generation() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState::default());

    let driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    let mut player = MpvPlayer::new(driver);
    let spec = StreamSpec::new("https://clear.example.invalid/index.m3u8", DrmScheme::None);

    player
        .load_stream(&spec, 42)
        .expect("unencrypted stream should load");
    assert_eq!(player.state(), PlaybackState::Loading { generation: 42 });
    assert_eq!(player.generation(), 42);

    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(
        s.commands,
        vec![vec![
            "loadfile",
            "https://clear.example.invalid/index.m3u8",
            "replace"
        ]]
    );
}

#[test]
fn mpv_event_log_message_redacts_secrets_and_query_strings() {
    let _guard = lock_test_guard();
    let canary_lines = [
        "Opening https://cdn.example.invalid/live.m3u8?token=TOK_CANARY&sig=SIG_CANARY",
        "Header Authorization: Bearer AUTH_CANARY_TOKEN",
        "Header Cookie: session=COOKIE_CANARY_VALUE; theme=dark",
        "Retry with Bearer STANDALONE_BEARER_CANARY",
        "Query token=KV_TOK_CANARY&sig=KV_SIG_CANARY",
    ];
    let mut initial = FakeMpvState::default();
    for line in canary_lines {
        initial.pending_events.push_back((
            MPV_EVENT_LOG_MESSAGE,
            CString::new("cplayer").unwrap(),
            CString::new("info").unwrap(),
            CString::new(line).unwrap(),
        ));
    }
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    let mut seen = Vec::new();
    while let Some(msg) = driver.poll_event(0.0) {
        seen.push(msg);
    }

    assert_eq!(seen.len(), canary_lines.len());
    assert_eq!(driver.redacted_logs(), seen.as_slice());

    for canary in [
        "TOK_CANARY",
        "SIG_CANARY",
        "AUTH_CANARY_TOKEN",
        "COOKIE_CANARY_VALUE",
        "STANDALONE_BEARER_CANARY",
        "KV_TOK_CANARY",
        "KV_SIG_CANARY",
        "?token=",
        "?sig=",
    ] {
        for msg in &seen {
            assert!(
                !msg.contains(canary),
                "secret canary '{canary}' leaked in MPV_EVENT_LOG_MESSAGE: {msg}"
            );
        }
    }

    assert!(seen[0].contains("https://cdn.example.invalid/live.m3u8"));
}

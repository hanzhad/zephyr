use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use contracts::common::PlaybackGen;
use player_mpv::libmpv::{
    LibMpvDriver, MpvApi, MpvEvent, MpvEventLogMessage, MpvHandle, MPV_EVENT_LOG_MESSAGE,
    MPV_EVENT_NONE,
};
use player_mpv::render::{
    GlProcResolver, MpvRenderApi, MpvRenderBackend, MpvRenderContextHandle, MpvVideoRenderBridge,
    VideoRenderTarget,
};
use player_mpv::{MediaEvent, MpvDriver, MpvError};

const MPV_EVENT_SHUTDOWN: c_int = 1;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

const MPV_END_FILE_REASON_EOF: c_int = 0;
const MPV_END_FILE_REASON_ERROR: c_int = 4;
const MPV_FORMAT_DOUBLE: c_int = 5;

const FAKE_GL_PROC_ADDR: usize = 0xDEAD_BEEF;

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
struct FakeMpvState {
    options: Vec<(String, String)>,
    commands: Vec<Vec<String>>,
    properties: Vec<(String, String)>,
    pending_events: VecDeque<QueuedEvent>,
    active_event: Option<Box<ActiveEvent>>,
    destroyed: bool,
}

struct ActiveEvent {
    _prop_name: Option<CString>,
    _time_pos: Option<Box<f64>>,
    _end_file: Option<Box<MpvEventEndFile>>,
    _property: Option<Box<MpvEventProperty>>,
    _log_msg: Option<Box<MpvEventLogMessage>>,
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
    _min_level: *const c_char,
) -> c_int {
    0
}

unsafe extern "C" fn fake_wait_event(_ctx: *mut MpvHandle, _timeout: f64) -> *mut MpvEvent {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    let active = match s.pending_events.pop_front() {
        Some(QueuedEvent::Simple {
            event_id,
            reply_userdata,
        }) => ActiveEvent {
            _prop_name: None,
            _time_pos: None,
            _end_file: None,
            _property: None,
            _log_msg: None,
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
                playlist_entry_id: 0,
                playlist_insert_id: 0,
                playlist_insert_num_entries: 0,
            });
            let data = (&mut *end_file as *mut MpvEventEndFile).cast::<c_void>();
            ActiveEvent {
                _prop_name: None,
                _time_pos: None,
                _end_file: Some(end_file),
                _property: None,
                _log_msg: None,
                event: MpvEvent {
                    event_id: MPV_EVENT_END_FILE,
                    error,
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
            let mut prop = Box::new(MpvEventProperty {
                name: prop_name.as_ptr(),
                format: MPV_FORMAT_DOUBLE,
                data: (&mut *time_pos as *mut f64).cast::<c_void>(),
            });
            let data = (&mut *prop as *mut MpvEventProperty).cast::<c_void>();
            ActiveEvent {
                _prop_name: Some(prop_name),
                _time_pos: Some(time_pos),
                _end_file: None,
                _property: Some(prop),
                _log_msg: None,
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
            _log_msg: None,
            event: MpvEvent {
                event_id: MPV_EVENT_NONE,
                error: 0,
                reply_userdata: 0,
                data: std::ptr::null_mut(),
            },
        },
    };
    let _ = MPV_EVENT_LOG_MESSAGE;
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

#[derive(Default)]
struct FakeRenderState {
    backends_created: Vec<MpvRenderBackend>,
    gl_proc_resolved: bool,
    free_calls: usize,
    rendered_gl: Vec<(u32, u32, u32)>,
    rendered_sw: Vec<(u32, u32, u32)>,
    update_cb: Option<(unsafe extern "C" fn(*mut c_void), *mut c_void)>,
}

// SAFETY: accessed only under RENDER_STATE mutex in serialized tests.
unsafe impl Send for FakeRenderState {}

static RENDER_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static RENDER_STATE: OnceLock<Mutex<FakeRenderState>> = OnceLock::new();

fn lock_render_guard() -> std::sync::MutexGuard<'static, ()> {
    RENDER_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn render_state() -> &'static Mutex<FakeRenderState> {
    RENDER_STATE.get_or_init(|| Mutex::new(FakeRenderState::default()))
}

fn reset_render_state() {
    *render_state().lock().unwrap_or_else(|e| e.into_inner()) = FakeRenderState::default();
}

unsafe extern "C" fn fake_render_create(
    backend: MpvRenderBackend,
    resolver: Option<&GlProcResolver>,
) -> Result<*mut MpvRenderContextHandle, c_int> {
    let mut s = render_state().lock().unwrap_or_else(|e| e.into_inner());
    if backend == MpvRenderBackend::OpenGl {
        if let Some(r) = resolver {
            let ptr = r("glBindFramebuffer");
            s.gl_proc_resolved = ptr == FAKE_GL_PROC_ADDR as *const c_void;
        }
    }
    s.backends_created.push(backend);
    Ok(std::ptr::dangling_mut::<MpvRenderContextHandle>())
}

unsafe extern "C" fn fake_render_set_update_cb(
    _ctx: *mut MpvRenderContextHandle,
    cb: Option<unsafe extern "C" fn(*mut c_void)>,
    cb_ctx: *mut c_void,
) {
    let mut s = render_state().lock().unwrap_or_else(|e| e.into_inner());
    s.update_cb = cb.map(|f| (f, cb_ctx));
}

unsafe extern "C" fn fake_render_frame(
    _ctx: *mut MpvRenderContextHandle,
    target: &VideoRenderTarget,
) -> c_int {
    let mut s = render_state().lock().unwrap_or_else(|e| e.into_inner());
    match target {
        VideoRenderTarget::GlFbo { fbo, width, height } => {
            s.rendered_gl.push((*fbo, *width, *height));
        }
        VideoRenderTarget::SwRgba {
            pixels: _,
            width,
            height,
            stride,
        } => {
            s.rendered_sw.push((*width, *height, *stride));
        }
    }
    0
}

unsafe extern "C" fn fake_render_free(_ctx: *mut MpvRenderContextHandle) {
    let mut s = render_state().lock().unwrap_or_else(|e| e.into_inner());
    s.free_calls += 1;
    s.update_cb = None;
}

fn trigger_fake_update() {
    let cb = {
        let s = render_state().lock().unwrap_or_else(|e| e.into_inner());
        s.update_cb
    };
    if let Some((f, ctx)) = cb {
        // SAFETY: callback and ctx were installed by MpvVideoRenderBridge and remain valid until detach.
        unsafe { f(ctx) };
    }
}

fn fake_render_api() -> MpvRenderApi {
    MpvRenderApi {
        create: fake_render_create,
        set_update_callback: fake_render_set_update_cb,
        render: fake_render_frame,
        free: fake_render_free,
    }
}

fn fake_gl_resolver() -> (GlProcResolver, Arc<AtomicBool>) {
    let called = Arc::new(AtomicBool::new(false));
    let called_clone = Arc::clone(&called);
    let resolver: GlProcResolver = Arc::new(move |sym: &str| {
        called_clone.store(true, Ordering::SeqCst);
        if sym == "glBindFramebuffer" {
            FAKE_GL_PROC_ADDR as *const c_void
        } else {
            std::ptr::null()
        }
    });
    (resolver, called)
}

#[test]
fn rapid_five_way_switch_fences_stale_events_and_emits_only_active_gen() {
    let _guard = lock_test_guard();
    let mut initial = FakeMpvState::default();

    // Queue stale events for gens 1 (A), 2 (B), 3 (Ch), 4 (YT) and active events for gen 5 (C).
    for stale_gen in 1u64..=4 {
        initial.pending_events.push_back(QueuedEvent::Simple {
            event_id: MPV_EVENT_FILE_LOADED,
            reply_userdata: stale_gen,
        });
        initial.pending_events.push_back(QueuedEvent::TimePos {
            reply_userdata: stale_gen,
            seconds: stale_gen as f64 * 10.0,
        });
        initial.pending_events.push_back(QueuedEvent::EndFile {
            reply_userdata: stale_gen,
            reason: MPV_END_FILE_REASON_EOF,
            error: 0,
        });
        initial.pending_events.push_back(QueuedEvent::EndFile {
            reply_userdata: stale_gen,
            reason: MPV_END_FILE_REASON_ERROR,
            error: -13,
        });
    }

    // Active generation 5 events.
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 5,
    });
    initial.pending_events.push_back(QueuedEvent::TimePos {
        reply_userdata: 5,
        seconds: 42.5,
    });
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 5,
        reason: MPV_END_FILE_REASON_EOF,
        error: 0,
    });
    initial.pending_events.push_back(QueuedEvent::EndFile {
        reply_userdata: 5,
        reason: MPV_END_FILE_REASON_ERROR,
        error: -13,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_SHUTDOWN,
        reply_userdata: 0,
    });

    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    // Simulate rapid 5-way A -> B -> Ch -> YT -> C switch.
    for (gen, url) in [
        (1, "https://stream.example.invalid/a.m3u8"),
        (2, "https://stream.example.invalid/b.m3u8"),
        (3, "https://stream.example.invalid/ch.m3u8"),
        (4, "https://stream.example.invalid/yt.m3u8"),
        (5, "https://stream.example.invalid/c.m3u8"),
    ] {
        driver.set_active_generation(PlaybackGen(gen));
        driver.load_file(url).expect("load_file");
    }
    assert_eq!(driver.active_generation(), Some(PlaybackGen(5)));

    let rx = driver
        .spawn_event_pump()
        .expect("spawn_event_pump should succeed");

    let mut events = Vec::new();
    while let Ok(ev) = rx.recv_timeout(Duration::from_secs(2)) {
        events.push(ev);
    }

    driver.shutdown_event_pump();

    assert_eq!(events.len(), 4, "expected only gen 5 events, got {events:?}");
    assert_eq!(
        events[0],
        MediaEvent::StreamReady {
            gen: PlaybackGen(5)
        }
    );
    assert_eq!(
        events[1],
        MediaEvent::PositionTick {
            gen: PlaybackGen(5),
            position_ms: 42_500,
        }
    );
    assert_eq!(
        events[2],
        MediaEvent::Ended {
            gen: PlaybackGen(5)
        }
    );
    assert!(matches!(
        &events[3],
        MediaEvent::Error {
            gen: PlaybackGen(5),
            message,
        } if !message.is_empty()
    ));
}

#[test]
fn nonblocking_stop_issues_stop_command_and_clears_active_generation() {
    let _guard = lock_test_guard();
    let mut initial = FakeMpvState::default();
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_FILE_LOADED,
        reply_userdata: 7,
    });
    initial.pending_events.push_back(QueuedEvent::TimePos {
        reply_userdata: 7,
        seconds: 12.0,
    });
    initial.pending_events.push_back(QueuedEvent::Simple {
        event_id: MPV_EVENT_SHUTDOWN,
        reply_userdata: 0,
    });
    reset_state(initial);

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    driver.set_active_generation(PlaybackGen(7));
    driver
        .load_file("https://stream.example.invalid/live.m3u8")
        .expect("load_file");
    assert_eq!(driver.active_generation(), Some(PlaybackGen(7)));

    driver
        .stop_nonblocking()
        .expect("stop_nonblocking should succeed");
    assert_eq!(driver.active_generation(), None);

    let rx = driver
        .spawn_event_pump()
        .expect("spawn_event_pump should succeed");
    let mut emitted = Vec::new();
    while let Ok(ev) = rx.recv_timeout(Duration::from_secs(2)) {
        emitted.push(ev);
    }
    driver.shutdown_event_pump();

    assert!(
        emitted.is_empty(),
        "events after stop_nonblocking cleared generation must be dropped; got {emitted:?}"
    );

    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    assert!(
        s.commands.iter().any(|cmd| cmd == &vec!["stop".to_string()]),
        "stop_nonblocking must issue libmpv stop command; got {:?}",
        s.commands
    );
}

#[test]
fn live_set_audio_device_updates_property_without_stopping_playback() {
    let _guard = lock_test_guard();
    reset_state(FakeMpvState::default());

    let mut driver = LibMpvDriver::from_api(fake_api()).expect("from_api should succeed");
    driver.set_active_generation(PlaybackGen(3));
    driver
        .load_file("https://stream.example.invalid/live.m3u8")
        .expect("load_file");

    driver
        .set_audio_device("alsa/plughw:CARD=vc4hdmi,DEV=0")
        .expect("first set_audio_device should succeed");
    driver
        .set_audio_device("alsa/default")
        .expect("second set_audio_device should succeed");

    let err = driver
        .set_audio_device("")
        .expect_err("empty audio device must be rejected");
    assert!(matches!(err, MpvError::InvalidInput(_)));

    assert_eq!(driver.active_generation(), Some(PlaybackGen(3)));

    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    assert!(
        s.properties
            .iter()
            .any(|(k, v)| k == "audio-device" && v == "alsa/plughw:CARD=vc4hdmi,DEV=0"),
        "expected vc4hdmi audio-device property write; got {:?}",
        s.properties
    );
    assert!(
        s.properties
            .iter()
            .any(|(k, v)| k == "audio-device" && v == "alsa/default"),
        "expected default audio-device property write; got {:?}",
        s.properties
    );
    assert!(
        s.commands.iter().all(|cmd| cmd.first().map(String::as_str) != Some("stop")),
        "live set_audio_device must not stop playback; got {:?}",
        s.commands
    );
}

#[test]
fn video_render_bridge_attach_gl_render_and_detach_via_fake_vtable() {
    let _guard = lock_render_guard();
    reset_render_state();

    let bridge = MpvVideoRenderBridge::from_api(fake_render_api());
    assert!(!bridge.has_pending_frame());

    let target = VideoRenderTarget::GlFbo {
        fbo: 7,
        width: 1280,
        height: 720,
    };
    assert_eq!(bridge.render_video(target.clone()), Ok(false));

    let (resolver, called) = fake_gl_resolver();
    bridge.attach_gl(resolver).expect("attach_gl should succeed");
    assert!(called.load(Ordering::SeqCst));

    trigger_fake_update();
    assert!(bridge.has_pending_frame());

    assert_eq!(bridge.render_video(target.clone()), Ok(true));
    assert!(!bridge.has_pending_frame());

    bridge.detach();
    assert!(!bridge.has_pending_frame());
    assert_eq!(bridge.render_video(target), Ok(false));

    let s = render_state().lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(s.backends_created, vec![MpvRenderBackend::OpenGl]);
    assert!(s.gl_proc_resolved);
    assert_eq!(s.rendered_gl, vec![(7, 1280, 720)]);
    assert_eq!(s.free_calls, 1);
}

#[test]
fn video_render_bridge_attach_sw_renders_rgba_buffer_and_detaches() {
    let _guard = lock_render_guard();
    reset_render_state();

    let bridge = MpvVideoRenderBridge::from_api(fake_render_api());
    bridge.attach_sw().expect("attach_sw should succeed");
    assert!(!bridge.has_pending_frame());

    trigger_fake_update();
    assert!(bridge.has_pending_frame());

    let width = 64u32;
    let height = 32u32;
    let stride = width * 4;
    let target = VideoRenderTarget::SwRgba {
        pixels: vec![0u8; (stride * height) as usize],
        width,
        height,
        stride,
    };
    assert_eq!(bridge.render_video(target.clone()), Ok(true));
    assert!(!bridge.has_pending_frame());

    bridge.detach();
    assert_eq!(bridge.render_video(target), Ok(false));

    let s = render_state().lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(s.backends_created, vec![MpvRenderBackend::Software]);
    assert_eq!(s.rendered_sw, vec![(width, height, stride)]);
    assert_eq!(s.free_calls, 1);
}

#[test]
fn video_render_bridge_reattach_frees_previous_context_first() {
    let _guard = lock_render_guard();
    reset_render_state();

    let bridge = MpvVideoRenderBridge::from_api(fake_render_api());
    let (resolver, _) = fake_gl_resolver();
    bridge.attach_gl(resolver).expect("attach_gl");
    {
        let s = render_state().lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(s.backends_created.len(), 1);
        assert_eq!(s.free_calls, 0);
    }

    bridge.attach_sw().expect("reattach as sw");
    {
        let s = render_state().lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(
            s.backends_created,
            vec![MpvRenderBackend::OpenGl, MpvRenderBackend::Software]
        );
        assert_eq!(s.free_calls, 1);
    }

    bridge.detach();
    let s = render_state().lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(s.free_calls, 2);
}
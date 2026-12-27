//! Failing `[test-writer]` integration tests for KA-7b2:
//! Wiring `LiveMediaPort` into `LiveState` (`LiveRuntime`) with all 6 invariants:
//! 1. HA-01 present-before-stop + never skip action even on render_and_present failure.
//! 2. Monotonic `LoadUrl` from `"stopped"` (never `set_paused(false)` from `"stopped"`).
//! 3. `Pause` from `"stopped"` is a no-op (subsequent `PlayPause` issues `LoadUrl`).
//! 4. Every exit from playback (`Stop`, `Back`, `Home`/`home`) stops mpv strictly after presenting `Home`.
//! 5. Error rollback + repaint for ALL media mutations (`load_url`, `set_paused`, `set_volume`, `set_muted`).
//! 6. Exact volume + mute sync when `VolUp` or `SetVolume` clears `muted` from `true` to `false`.

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app::{LiveMediaPort, LiveRuntime};
use contracts::common::{KeyCode, PlaybackGen};
use hal_cec::{CecError, CecInputPort};
use hal_drm_egl::LinuxFbScanout;
use hal_input::EvdevInputPort;

const WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const V1_SET_VOLUME_42: &str =
    r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":42}}}}"#;
const V1_SET_VOLUME_90: &str =
    r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":90}}}}"#;

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let pid = std::process::id();
        let seq = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("zephyr-{prefix}-{pid}-{nanos}-{seq}"));
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn create_temp_fb(root: &Path) -> (PathBuf, LinuxFbScanout) {
    let fb_path = root.join("fb0");
    let sysfs_dir = root.join("sysfs-fb0");
    fs::create_dir_all(&sysfs_dir).expect("create temp sysfs dir");
    fs::write(&fb_path, []).expect("create temp fb file");
    fs::write(sysfs_dir.join("virtual_size"), "64,36\n").expect("write virtual_size");
    fs::write(sysfs_dir.join("bits_per_pixel"), "16\n").expect("write bits_per_pixel");
    let scanout = LinuxFbScanout::new(&fb_path, &sysfs_dir).expect("construct LinuxFbScanout");
    (fb_path, scanout)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MediaCall {
    LoadUrl { url: String, gen: PlaybackGen },
    SetPaused(bool),
    StopNonblocking,
    SetVolume(u8),
    SetMuted(bool),
}

struct ControllableMediaPort {
    calls: Mutex<Vec<MediaCall>>,
    event_log: Arc<Mutex<Vec<String>>>,
    event_tx: mpsc::Sender<String>,
    fail_load_url: AtomicBool,
    fail_set_paused: AtomicBool,
    fail_set_volume: AtomicBool,
    fail_set_muted: AtomicBool,
}

impl ControllableMediaPort {
    fn new(event_log: Arc<Mutex<Vec<String>>>, event_tx: mpsc::Sender<String>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            event_log,
            event_tx,
            fail_load_url: AtomicBool::new(false),
            fail_set_paused: AtomicBool::new(false),
            fail_set_volume: AtomicBool::new(false),
            fail_set_muted: AtomicBool::new(false),
        }
    }

    fn calls(&self) -> Vec<MediaCall> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn clear_calls(&self) {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn push_event(&self, event: String) {
        self.event_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(event.clone());
        let _ = self.event_tx.send(event);
    }
}

impl LiveMediaPort for ControllableMediaPort {
    fn load_url(&self, url: &str, gen: PlaybackGen) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::LoadUrl {
                url: url.to_owned(),
                gen,
            });
        self.push_event(format!("load_url:{}", gen.0));
        if self.fail_load_url.load(Ordering::Acquire) {
            return Err("injected load_url error".to_owned());
        }
        Ok(())
    }

    fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::SetPaused(paused));
        self.push_event(format!("set_paused:{paused}"));
        if self.fail_set_paused.load(Ordering::Acquire) {
            return Err("injected set_paused error".to_owned());
        }
        Ok(())
    }

    fn stop_nonblocking(&self) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::StopNonblocking);
        self.push_event("stop_nonblocking".to_owned());
        Ok(())
    }

    fn set_volume(&self, volume: u8) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::SetVolume(volume));
        self.push_event(format!("set_volume:{volume}"));
        if self.fail_set_volume.load(Ordering::Acquire) {
            return Err("injected set_volume error".to_owned());
        }
        Ok(())
    }

    fn set_muted(&self, muted: bool) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::SetMuted(muted));
        self.push_event(format!("set_muted:{muted}"));
        if self.fail_set_muted.load(Ordering::Acquire) {
            return Err("injected set_muted error".to_owned());
        }
        Ok(())
    }
}

struct QueueCecInput {
    queue: Mutex<VecDeque<KeyCode>>,
}

impl QueueCecInput {
    fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
        }
    }

    fn push_key(&self, key: KeyCode) {
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(key);
    }
}

impl CecInputPort for QueueCecInput {
    fn poll_key(&self) -> Result<Option<KeyCode>, CecError> {
        Ok(self
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front())
    }
}

struct QueueEvdevInput {
    queue: Mutex<VecDeque<KeyCode>>,
}

impl QueueEvdevInput {
    fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
        }
    }

    fn push_key(&self, key: KeyCode) {
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(key);
    }
}

impl EvdevInputPort for QueueEvdevInput {
    fn next_key(&self) -> Option<KeyCode> {
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
    }
}

struct Harness {
    _dir: TempDirGuard,
    runtime: Option<LiveRuntime>,
    addr: SocketAddr,
    media: Arc<ControllableMediaPort>,
    cec: Arc<QueueCecInput>,
    evdev: Arc<QueueEvdevInput>,
    event_log: Arc<Mutex<Vec<String>>>,
    event_rx: mpsc::Receiver<String>,
    present_rx: mpsc::Receiver<(String, u64)>,
    last_present: Arc<Mutex<Option<String>>>,
    fb_path: Option<PathBuf>,
}

impl Harness {
    fn new(prefix: &str, with_fb: bool) -> Self {
        let dir = TempDirGuard::new(prefix);
        let data_dir = dir.path().join("data");
        let (fb_path, fb_scanout) = if with_fb {
            let (p, fb) = create_temp_fb(dir.path());
            (Some(p), Some(fb))
        } else {
            (None, None)
        };

        let event_log = Arc::new(Mutex::new(Vec::new()));
        let (event_tx, event_rx) = mpsc::channel();
        let (present_tx, present_rx) = mpsc::channel();
        let last_present = Arc::new(Mutex::new(None));

        let media = Arc::new(ControllableMediaPort::new(
            Arc::clone(&event_log),
            event_tx.clone(),
        ));
        let cec = Arc::new(QueueCecInput::new());
        let evdev = Arc::new(QueueEvdevInput::new());

        let hook_log = Arc::clone(&event_log);
        let hook_tx = event_tx;
        let hook_last = Arc::clone(&last_present);
        let on_present: Arc<dyn Fn(&str, u64) + Send + Sync> = Arc::new(move |screen, frames| {
            let entry = format!("present:{screen}");
            hook_log
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(entry.clone());
            *hook_last.lock().unwrap_or_else(|e| e.into_inner()) = Some(screen.to_owned());
            let _ = hook_tx.send(entry);
            let _ = present_tx.send((screen.to_owned(), frames));
        });

        let runtime = LiveRuntime::start_with_backends(
            "127.0.0.1:0",
            &data_dir,
            fb_scanout,
            Arc::clone(&media) as Arc<dyn LiveMediaPort>,
            Arc::clone(&cec) as Arc<dyn CecInputPort>,
            Arc::clone(&evdev) as Arc<dyn EvdevInputPort>,
            Some(on_present),
        )
        .expect("start_with_backends should succeed");
        let addr = runtime.local_addr().expect("runtime local_addr");

        Self {
            _dir: dir,
            runtime: Some(runtime),
            addr,
            media,
            cec,
            evdev,
            event_log,
            event_rx,
            present_rx,
            last_present,
            fb_path,
        }
    }

    fn clear_events(&self) {
        self.media.clear_calls();
        self.event_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        while self.event_rx.try_recv().is_ok() {}
    }

    fn events(&self) -> Vec<String> {
        self.event_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn last_present_screen(&self) -> Option<String> {
        self.last_present
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn wait_for_event_prefix(&self, prefix: &str) -> String {
        loop {
            let ev = self
                .event_rx
                .recv_timeout(WAIT_TIMEOUT)
                .unwrap_or_else(|err| {
                    panic!(
                        "timed out waiting for event prefix '{prefix}': {err}; log={:?}",
                        self.events()
                    )
                });
            if ev.starts_with(prefix) {
                return ev;
            }
        }
    }

    fn wait_for_present_after(&self, screen: &str, min_frame: u64) -> u64 {
        loop {
            let (seen, frame) = self
                .present_rx
                .recv_timeout(WAIT_TIMEOUT)
                .unwrap_or_else(|err| {
                    panic!(
                        "timed out waiting for present('{screen}') after frame {min_frame}: {err}"
                    )
                });
            if seen == screen && frame > min_frame {
                return frame;
            }
        }
    }

    fn presented_frames(&self) -> u64 {
        self.runtime.as_ref().expect("runtime active").presented_frames()
    }

    fn ws_connect(&self) -> TcpStream {
        let mut stream =
            TcpStream::connect_timeout(&self.addr, Duration::from_secs(2)).expect("connect ws");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("set ws read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .expect("set ws write timeout");

        let req = "GET /ws HTTP/1.1\r\n\
                   Host: 127.0.0.1\r\n\
                   Upgrade: websocket\r\n\
                   Connection: Upgrade\r\n\
                   Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                   Sec-WebSocket-Version: 13\r\n\
                   \r\n";
        stream.write_all(req.as_bytes()).expect("write ws upgrade");
        stream.flush().expect("flush ws upgrade");

        let mut buf = Vec::new();
        let mut byte = [0u8; 1];
        while !buf.ends_with(b"\r\n\r\n") {
            let n = stream.read(&mut byte).expect("read ws upgrade response");
            assert!(n > 0, "unexpected EOF during ws upgrade");
            buf.push(byte[0]);
        }
        let response = String::from_utf8(buf).expect("utf-8 ws upgrade response");
        assert!(
            response.starts_with("HTTP/1.1 101 Switching Protocols"),
            "expected 101 Switching Protocols, got: {response}"
        );
        stream
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown();
        }
    }
}

fn ws_send_masked_text(stream: &mut TcpStream, payload: &str, mask: [u8; 4]) {
    let bytes = payload.as_bytes();
    assert!(bytes.len() < 126, "test payload must fit in 7-bit length");
    let mut frame = Vec::with_capacity(6 + bytes.len());
    frame.push(0x81);
    frame.push(0x80 | (bytes.len() as u8));
    frame.extend_from_slice(&mask);
    for (i, b) in bytes.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    stream.write_all(&frame).expect("write masked ws frame");
    stream.flush().expect("flush masked ws frame");
}

fn ws_read_text(stream: &mut TcpStream) -> String {
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).expect("read ws frame header");
    assert_eq!(hdr[0], 0x81, "expected final text frame (0x81)");
    assert_eq!(hdr[1] & 0x80, 0, "server frame must not be masked");

    let len = match hdr[1] & 0x7f {
        126 => {
            let mut ext = [0u8; 2];
            stream.read_exact(&mut ext).expect("read extended len");
            u16::from_be_bytes(ext) as usize
        }
        other => other as usize,
    };

    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).expect("read ws payload");
    String::from_utf8(payload).expect("utf-8 ws payload")
}

fn ws_cmd(ws: &mut TcpStream, payload: &str) -> String {
    ws_send_masked_text(ws, payload, [0x11, 0x22, 0x33, 0x44]);
    ws_read_text(ws)
}

fn ws_key(ws: &mut TcpStream, key: &str) -> String {
    ws_cmd(ws, &format!(r#"{{"key":"{key}"}}"#))
}

#[test]
fn ha01_hw_back_presents_home_strictly_before_stop_nonblocking() {
    let h = Harness::new("ka7b2-ha01-order", false);

    // Start playback via CEC PlayPause.
    h.cec.push_key(KeyCode::PlayPause);
    h.wait_for_event_prefix("load_url:");
    h.clear_events();

    // Exit playback via CEC Back; Home must be presented strictly before stop_nonblocking.
    h.cec.push_key(KeyCode::Back);
    h.wait_for_event_prefix("stop_nonblocking");

    let events = h.events();
    let present_idx = events
        .iter()
        .position(|e| e == "present:home")
        .unwrap_or_else(|| {
            panic!("expected present:home before stop_nonblocking, got {events:?}")
        });
    let stop_idx = events
        .iter()
        .position(|e| e == "stop_nonblocking")
        .expect("stop_nonblocking present");
    assert!(
        present_idx < stop_idx,
        "HA-01 violated: present:home (idx {present_idx}) must precede stop_nonblocking (idx {stop_idx}); events={events:?}"
    );
    let stop_count = events
        .iter()
        .filter(|e| e.as_str() == "stop_nonblocking")
        .count();
    assert_eq!(
        stop_count, 1,
        "expected stop_nonblocking exactly once, got {events:?}"
    );
}

#[test]
fn ha01_render_failure_still_dispatches_stop_nonblocking_and_media_actions_once() {
    let h = Harness::new("ka7b2-ha01-render-fail", true);
    let mut ws = h.ws_connect();

    let play_reply = ws_key(&mut ws, "Play");
    assert!(
        play_reply.contains(r#""screen":"player""#) && play_reply.contains(r#""playback":"playing""#),
        "expected player/playing after Play, got {play_reply}"
    );
    h.clear_events();

    // Remove the framebuffer file so render_and_present() deterministically fails with NotFound.
    let fb_path = h.fb_path.as_ref().expect("fb_path set");
    fs::remove_file(fb_path).expect("remove fb0 to force render_and_present failure");

    let stop_reply = ws_key(&mut ws, "Stop");
    assert!(
        stop_reply.contains(r#""type":"error""#),
        "expected WS error when render_and_present fails on Stop, got {stop_reply}"
    );
    let calls = h.media.calls();
    let stop_count = calls
        .iter()
        .filter(|c| matches!(c, MediaCall::StopNonblocking))
        .count();
    assert_eq!(
        stop_count, 1,
        "HA-01 violated: stop_nonblocking must still be dispatched exactly once on render error; calls={calls:?}"
    );

    // Also verify another MediaAction (Mute) is still dispatched exactly once on render error.
    h.clear_events();
    let mute_reply = ws_key(&mut ws, "Mute");
    assert!(
        mute_reply.contains(r#""type":"error""#),
        "expected WS error when render_and_present fails on Mute, got {mute_reply}"
    );
    let mute_calls = h.media.calls();
    assert_eq!(
        mute_calls,
        vec![MediaCall::SetMuted(true)],
        "expected SetMuted(true) exactly once even when render_and_present fails; calls={mute_calls:?}"
    );
}

#[test]
fn load_url_from_stopped_is_monotonic_and_never_calls_set_paused_false() {
    let h = Harness::new("ka7b2-monotonic-load", false);
    let mut ws = h.ws_connect();

    // 1. Play from Home/stopped.
    let r1 = ws_key(&mut ws, "Play");
    assert!(r1.contains(r#""playback":"playing""#), "r1={r1}");
    let _ = ws_key(&mut ws, "Stop");

    // 2. Select on Catalog (Home focus=0 -> Catalog -> Select).
    let _ = ws_key(&mut ws, "Select");
    let r2 = ws_key(&mut ws, "Select");
    assert!(
        r2.contains(r#""screen":"player""#) && r2.contains(r#""playback":"playing""#),
        "r2={r2}"
    );
    let _ = ws_key(&mut ws, "Stop");

    // 3. Select on Search (Home focus=1 -> Search -> Select).
    let _ = ws_key(&mut ws, "Down");
    let _ = ws_key(&mut ws, "Select");
    let r3 = ws_key(&mut ws, "Select");
    assert!(
        r3.contains(r#""screen":"player""#) && r3.contains(r#""playback":"playing""#),
        "r3={r3}"
    );
    let _ = ws_key(&mut ws, "Stop");

    // 4. PlayPause from Home/stopped.
    let r4 = ws_key(&mut ws, "PlayPause");
    assert!(
        r4.contains(r#""screen":"player""#) && r4.contains(r#""playback":"playing""#),
        "r4={r4}"
    );
    let _ = ws_key(&mut ws, "Stop");

    // 5. Select on Player while playback == "stopped" (Home focus=3 -> Player, then Select).
    let _ = ws_key(&mut ws, "Down");
    let _ = ws_key(&mut ws, "Down");
    let _ = ws_key(&mut ws, "Down");
    let _ = ws_key(&mut ws, "Select");
    let r5 = ws_key(&mut ws, "Select");
    assert!(
        r5.contains(r#""screen":"player""#) && r5.contains(r#""playback":"playing""#),
        "r5={r5}"
    );
    let _ = ws_key(&mut ws, "Stop");

    // 6. PlayPause from stopped via HW evdev input.
    let frames_before = h.presented_frames();
    h.evdev.push_key(KeyCode::PlayPause);
    h.wait_for_present_after("player", frames_before);
    h.wait_for_event_prefix("load_url:");

    let calls = h.media.calls();
    assert!(
        !calls.iter().any(|c| matches!(c, MediaCall::SetPaused(false))),
        "must NEVER dispatch SetPaused(false) when starting from stopped; calls={calls:?}"
    );
    let gens: Vec<u64> = calls
        .iter()
        .filter_map(|c| match c {
            MediaCall::LoadUrl { gen, .. } => Some(gen.0),
            _ => None,
        })
        .collect();
    assert_eq!(
        gens.len(),
        6,
        "expected 6 LoadUrl calls from stopped transitions, got gens={gens:?} calls={calls:?}"
    );
    for pair in gens.windows(2) {
        assert!(
            pair[1] > pair[0],
            "PlaybackGen must strictly increase across LoadUrl calls: {gens:?}"
        );
    }
}

#[test]
fn pause_from_stopped_is_noop_and_subsequent_play_pause_loads_url() {
    let h = Harness::new("ka7b2-pause-noop", false);
    let mut ws = h.ws_connect();

    // Pause from stopped must be a no-op with NO set_paused call.
    let pause_stopped = ws_key(&mut ws, "Pause");
    assert!(
        pause_stopped.contains(r#""playback":"stopped""#),
        "Pause from stopped must keep playback==stopped, got {pause_stopped}"
    );
    assert!(
        !h.media
            .calls()
            .iter()
            .any(|c| matches!(c, MediaCall::SetPaused(_))),
        "Pause from stopped must dispatch NO set_paused; calls={:?}",
        h.media.calls()
    );

    // Subsequent PlayPause must issue LoadUrl, NOT SetPaused(false).
    let play_after = ws_key(&mut ws, "PlayPause");
    assert!(
        play_after.contains(r#""screen":"player""#) && play_after.contains(r#""playback":"playing""#),
        "PlayPause after Pause-from-stopped must play, got {play_after}"
    );
    let calls = h.media.calls();
    assert!(
        calls.iter().any(|c| matches!(c, MediaCall::LoadUrl { .. })),
        "expected LoadUrl after PlayPause from stopped; calls={calls:?}"
    );
    assert!(
        !calls.iter().any(|c| matches!(c, MediaCall::SetPaused(false))),
        "must NOT dispatch SetPaused(false) after Pause-from-stopped; calls={calls:?}"
    );

    // Pause from playing -> paused (SetPaused(true)).
    h.clear_events();
    let pause_playing = ws_key(&mut ws, "Pause");
    assert!(
        pause_playing.contains(r#""playback":"paused""#),
        "Pause from playing must pause, got {pause_playing}"
    );
    assert_eq!(h.media.calls(), vec![MediaCall::SetPaused(true)]);

    // PlayPause from paused -> playing (SetPaused(false)).
    h.clear_events();
    let resume = ws_key(&mut ws, "PlayPause");
    assert!(
        resume.contains(r#""playback":"playing""#),
        "PlayPause from paused must resume, got {resume}"
    );
    assert_eq!(h.media.calls(), vec![MediaCall::SetPaused(false)]);

    // Second Pause from already-paused must NOT dispatch another SetPaused(true).
    let _ = ws_key(&mut ws, "Pause");
    h.clear_events();
    let pause_again = ws_key(&mut ws, "Pause");
    assert!(
        pause_again.contains(r#""playback":"paused""#),
        "Pause while paused must stay paused, got {pause_again}"
    );
    assert!(
        h.media.calls().is_empty(),
        "Pause while already paused must be a no-op; calls={:?}",
        h.media.calls()
    );
}

#[test]
fn every_exit_from_playback_stops_mpv_after_presenting_home() {
    let h = Harness::new("ka7b2-exit-stops", false);
    let mut ws = h.ws_connect();

    let cases: [(&str, bool); 6] = [
        ("Stop", false),
        ("Back", false),
        ("Home", false),
        ("home", false),
        ("Back", true),
        ("Home", true),
    ];

    for (exit_key, pause_first) in cases {
        let play_reply = ws_key(&mut ws, "Play");
        assert!(play_reply.contains(r#""playback":"playing""#), "play_reply={play_reply}");
        if pause_first {
            let pause_reply = ws_key(&mut ws, "Pause");
            assert!(pause_reply.contains(r#""playback":"paused""#), "pause_reply={pause_reply}");
        }

        h.clear_events();
        let exit_reply = ws_key(&mut ws, exit_key);
        assert!(
            exit_reply.contains(r#""screen":"home""#) && exit_reply.contains(r#""playback":"stopped""#),
            "exit_key={exit_key} pause_first={pause_first}: expected home/stopped, got {exit_reply}"
        );

        let events = h.events();
        let present_idx = events
            .iter()
            .position(|e| e == "present:home")
            .unwrap_or_else(|| {
                panic!(
                    "exit_key={exit_key} pause_first={pause_first}: missing present:home in {events:?}"
                )
            });
        let stop_idx = events
            .iter()
            .position(|e| e == "stop_nonblocking")
            .unwrap_or_else(|| {
                panic!(
                    "exit_key={exit_key} pause_first={pause_first}: missing stop_nonblocking in {events:?}"
                )
            });
        assert!(
            present_idx < stop_idx,
            "exit_key={exit_key} pause_first={pause_first}: present:home must precede stop_nonblocking; events={events:?}"
        );
        let stop_count = events
            .iter()
            .filter(|e| e.as_str() == "stop_nonblocking")
            .count();
        assert_eq!(stop_count, 1, "expected exactly 1 stop_nonblocking, got {events:?}");
    }
}

#[test]
fn media_errors_rollback_all_fields_repaint_and_return_ws_error() {
    let h = Harness::new("ka7b2-error-rollback", false);
    let mut ws = h.ws_connect();

    // 1. load_url error from Home/stopped -> rolls back to home/stopped, last on_present == "home".
    h.media.fail_load_url.store(true, Ordering::Release);
    let err_load = ws_key(&mut ws, "Play");
    assert!(
        err_load.contains(r#""type":"error""#),
        "expected WS error on load_url failure, got {err_load}"
    );
    assert_eq!(
        h.last_present_screen().as_deref(),
        Some("home"),
        "expected last on_present to match rolled-back screen 'home' on load_url failure"
    );
    let state_after_load = ws_key(&mut ws, "Back");
    assert!(
        state_after_load.contains(r#""screen":"home""#)
            && state_after_load.contains(r#""playback":"stopped""#),
        "expected rolled-back home/stopped after load_url error, got {state_after_load}"
    );

    // 1b. HW path load_url error -> also rolls back and repaints 'home'.
    h.clear_events();
    h.cec.push_key(KeyCode::PlayPause);
    h.wait_for_event_prefix("load_url:");
    h.wait_for_event_prefix("present:home");
    assert_eq!(
        h.last_present_screen().as_deref(),
        Some("home"),
        "HW load_url error must roll back and repaint 'home'"
    );
    h.media.fail_load_url.store(false, Ordering::Release);

    // 2. set_paused error from player/playing -> rolls back to player/playing.
    let play_ok = ws_key(&mut ws, "Play");
    assert!(play_ok.contains(r#""playback":"playing""#), "play_ok={play_ok}");
    h.media.fail_set_paused.store(true, Ordering::Release);
    let err_pause = ws_key(&mut ws, "Pause");
    assert!(
        err_pause.contains(r#""type":"error""#),
        "expected WS error on set_paused failure, got {err_pause}"
    );
    assert_eq!(
        h.last_present_screen().as_deref(),
        Some("player"),
        "expected last on_present to match rolled-back screen 'player' on set_paused failure"
    );
    let state_after_pause = ws_key(&mut ws, "Down");
    assert!(
        state_after_pause.contains(r#""screen":"player""#)
            && state_after_pause.contains(r#""playback":"playing""#),
        "expected rolled-back player/playing after set_paused error, got {state_after_pause}"
    );
    h.media.fail_set_paused.store(false, Ordering::Release);

    // 3. set_volume error when muted=true -> VolUp rolls back BOTH volume (65) and muted (true).
    let muted_ok = ws_key(&mut ws, "Mute");
    assert!(
        muted_ok.contains(r#""volume":65"#) && muted_ok.contains(r#""muted":true"#),
        "muted_ok={muted_ok}"
    );
    h.media.fail_set_volume.store(true, Ordering::Release);
    let err_volup = ws_key(&mut ws, "VolUp");
    assert!(
        err_volup.contains(r#""type":"error""#),
        "expected WS error on set_volume failure during VolUp, got {err_volup}"
    );
    let state_after_volup = ws_key(&mut ws, "Down");
    assert!(
        state_after_volup.contains(r#""volume":65"#)
            && state_after_volup.contains(r#""muted":true"#),
        "expected BOTH volume=65 and muted=true rolled back after VolUp set_volume error, got {state_after_volup}"
    );

    let err_setvol = ws_cmd(&mut ws, V1_SET_VOLUME_90);
    assert!(
        err_setvol.contains(r#""type":"error""#),
        "expected WS error on SetVolume failure, got {err_setvol}"
    );
    let state_after_setvol = ws_key(&mut ws, "Down");
    assert!(
        state_after_setvol.contains(r#""volume":65"#)
            && state_after_setvol.contains(r#""muted":true"#),
        "expected volume=65 and muted=true rolled back after SetVolume error, got {state_after_setvol}"
    );
    h.media.fail_set_volume.store(false, Ordering::Release);

    // 4. set_muted error -> Mute rolls back muted=true, and VolUp rolls back BOTH volume and muted.
    h.media.fail_set_muted.store(true, Ordering::Release);
    let err_mute = ws_key(&mut ws, "Mute");
    assert!(
        err_mute.contains(r#""type":"error""#),
        "expected WS error on set_muted failure during Mute, got {err_mute}"
    );
    let state_after_mute = ws_key(&mut ws, "Down");
    assert!(
        state_after_mute.contains(r#""muted":true"#),
        "expected muted=true rolled back after set_muted error, got {state_after_mute}"
    );

    let err_volup_unmute = ws_key(&mut ws, "VolUp");
    assert!(
        err_volup_unmute.contains(r#""type":"error""#),
        "expected WS error on set_muted failure during VolUp unmute, got {err_volup_unmute}"
    );
    let state_after_volup_unmute = ws_key(&mut ws, "Down");
    assert!(
        state_after_volup_unmute.contains(r#""volume":65"#)
            && state_after_volup_unmute.contains(r#""muted":true"#),
        "expected BOTH volume=65 and muted=true rolled back after VolUp set_muted error, got {state_after_volup_unmute}"
    );
}

#[test]
fn vol_up_and_set_volume_unmute_dispatch_both_set_volume_and_set_muted_false() {
    let h = Harness::new("ka7b2-vol-mute-sync", false);
    let mut ws = h.ws_connect();

    // 1. Mute -> muted=true, volume=65.
    let muted = ws_key(&mut ws, "Mute");
    assert!(
        muted.contains(r#""muted":true"#) && muted.contains(r#""volume":65"#),
        "muted={muted}"
    );
    assert!(h.media.calls().contains(&MediaCall::SetMuted(true)));
    h.clear_events();

    // 2. VolUp while muted -> volume=70, muted=false; dispatch BOTH SetVolume(70) AND SetMuted(false).
    let volup = ws_key(&mut ws, "VolUp");
    assert!(
        volup.contains(r#""volume":70"#) && volup.contains(r#""muted":false"#),
        "volup={volup}"
    );
    let volup_calls = h.media.calls();
    assert!(
        volup_calls.contains(&MediaCall::SetVolume(70)),
        "expected SetVolume(70) on VolUp, got {volup_calls:?}"
    );
    assert!(
        volup_calls.contains(&MediaCall::SetMuted(false)),
        "expected SetMuted(false) on VolUp unmute, got {volup_calls:?}"
    );

    // 3. Mute again, then canonical v1 SetVolume(42) -> BOTH SetVolume(42) AND SetMuted(false).
    let _ = ws_key(&mut ws, "Mute");
    h.clear_events();
    let setvol = ws_cmd(&mut ws, V1_SET_VOLUME_42);
    assert!(
        setvol.contains(r#""volume":42"#) && setvol.contains(r#""muted":false"#),
        "setvol={setvol}"
    );
    let setvol_calls = h.media.calls();
    assert!(
        setvol_calls.contains(&MediaCall::SetVolume(42)),
        "expected SetVolume(42) on SetVolume, got {setvol_calls:?}"
    );
    assert!(
        setvol_calls.contains(&MediaCall::SetMuted(false)),
        "expected SetMuted(false) on SetVolume unmute, got {setvol_calls:?}"
    );

    // 4. Mute and VolumeUp via HW CEC input -> BOTH SetVolume(47) AND SetMuted(false).
    h.clear_events();
    let f0 = h.presented_frames();
    h.cec.push_key(KeyCode::Mute);
    h.wait_for_present_after("home", f0);
    h.wait_for_event_prefix("set_muted:true");
    h.clear_events();

    let f1 = h.presented_frames();
    h.cec.push_key(KeyCode::VolumeUp);
    h.wait_for_present_after("home", f1);
    let hw_calls = h.media.calls();
    assert!(
        hw_calls.contains(&MediaCall::SetVolume(47)),
        "expected SetVolume(47) on HW VolumeUp, got {hw_calls:?}"
    );
    assert!(
        hw_calls.contains(&MediaCall::SetMuted(false)),
        "expected SetMuted(false) on HW VolumeUp unmute, got {hw_calls:?}"
    );
}

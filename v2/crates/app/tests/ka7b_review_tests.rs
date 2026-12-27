//! Auto-review regression tests for KA-7b (`LiveRuntime` player state transitions
//! and `PlaybackGen` handling).

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::{LiveMediaPort, LiveRuntime};
use contracts::common::{KeyCode, PlaybackGen};
use hal_cec::{CecInputPort, FakeCecInput};
use hal_input::EvdevInputPort;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("zephyr_ka7b_review_{label}_{pid}_{seq}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MediaCall {
    LoadUrl { url: String, gen: PlaybackGen },
    SetPaused(bool),
    StopNonblocking,
    SetVolume(u8),
    SetMuted(bool),
}

struct RecordingMediaPort {
    calls: Mutex<Vec<MediaCall>>,
}

impl RecordingMediaPort {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
        }
    }

    fn record(&self, call: MediaCall) {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(call);
    }

    fn calls(&self) -> Vec<MediaCall> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl LiveMediaPort for RecordingMediaPort {
    fn load_url(&self, url: &str, gen: PlaybackGen) -> Result<(), String> {
        self.record(MediaCall::LoadUrl {
            url: url.to_owned(),
            gen,
        });
        Ok(())
    }

    fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.record(MediaCall::SetPaused(paused));
        Ok(())
    }

    fn stop_nonblocking(&self) -> Result<(), String> {
        self.record(MediaCall::StopNonblocking);
        Ok(())
    }

    fn set_volume(&self, volume: u8) -> Result<(), String> {
        self.record(MediaCall::SetVolume(volume));
        Ok(())
    }

    fn set_muted(&self, muted: bool) -> Result<(), String> {
        self.record(MediaCall::SetMuted(muted));
        Ok(())
    }
}

struct IdleEvdevInput;

impl EvdevInputPort for IdleEvdevInput {
    fn next_key(&self) -> Option<KeyCode> {
        None
    }
}

fn ws_connect(addr: SocketAddr) -> TcpStream {
    let mut stream = TcpStream::connect(addr).expect("connect to live ws server");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set_read_timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("set_write_timeout");

    let req = format!(
        "GET /ws HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).expect("write ws upgrade");
    stream.flush().expect("flush ws upgrade");

    let mut hdr = Vec::new();
    let mut byte = [0u8; 1];
    while !hdr.ends_with(b"\r\n\r\n") {
        let n = stream.read(&mut byte).expect("read ws upgrade response");
        assert!(n > 0, "unexpected EOF during ws upgrade");
        hdr.push(byte[0]);
    }
    let hdr_str = String::from_utf8_lossy(&hdr);
    assert!(
        hdr_str.starts_with("HTTP/1.1 101"),
        "expected 101 Switching Protocols, got: {hdr_str}"
    );
    stream
}

fn ws_send_text(stream: &mut TcpStream, text: &str, mask_seed: u8) {
    let payload = text.as_bytes();
    let mask = [
        mask_seed,
        mask_seed.wrapping_add(17),
        mask_seed.wrapping_add(53),
        mask_seed.wrapping_add(97),
    ];
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x81);
    if payload.len() < 126 {
        frame.push(0x80 | (payload.len() as u8));
    } else {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    for (i, &b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i & 3]);
    }
    stream.write_all(&frame).expect("write ws text frame");
    stream.flush().expect("flush ws text frame");
}

fn ws_recv_text(stream: &mut TcpStream) -> String {
    let mut header = [0u8; 2];
    stream.read_exact(&mut header).expect("read ws frame header");
    let opcode = header[0] & 0x0f;
    assert_eq!(opcode, 0x01, "expected text frame opcode, got {opcode}");
    let masked = (header[1] & 0x80) != 0;
    let mut len = (header[1] & 0x7f) as usize;
    if len == 126 {
        let mut ext = [0u8; 2];
        stream.read_exact(&mut ext).expect("read ws ext16");
        len = u16::from_be_bytes(ext) as usize;
    } else if len == 127 {
        let mut ext = [0u8; 8];
        stream.read_exact(&mut ext).expect("read ws ext64");
        len = u64::from_be_bytes(ext) as usize;
    }
    let mut mask = [0u8; 4];
    if masked {
        stream.read_exact(&mut mask).expect("read ws mask");
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).expect("read ws payload");
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i & 3];
        }
    }
    String::from_utf8(payload).expect("ws payload utf8")
}

fn send_cmd(stream: &mut TcpStream, json: &str, seed: u8) -> String {
    ws_send_text(stream, json, seed);
    ws_recv_text(stream)
}

fn start_runtime(label: &str) -> (TempDir, Arc<RecordingMediaPort>, LiveRuntime) {
    let tmp = TempDir::new(label);
    let media = Arc::new(RecordingMediaPort::new());
    let cec: Arc<dyn CecInputPort> = Arc::new(FakeCecInput::unavailable("test"));
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(IdleEvdevInput);
    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        tmp.path(),
        None,
        media.clone(),
        cec,
        evdev,
        None,
    )
    .expect("start_with_backends");
    (tmp, media, runtime)
}

#[test]
fn play_stop_playpause_issues_load_url_with_monotonic_gen() {
    let (_tmp, media, runtime) = start_runtime("stop_playpause");
    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let r1 = send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    assert!(r1.contains(r#""playback":"playing""#), "unexpected: {r1}");

    let r2 = send_cmd(&mut ws, r#"{"key":"Stop"}"#, 2);
    assert!(r2.contains(r#""playback":"stopped""#), "unexpected: {r2}");

    let r3 = send_cmd(&mut ws, r#"{"key":"PlayPause"}"#, 3);
    assert!(r3.contains(r#""playback":"playing""#), "unexpected: {r3}");
    assert!(r3.contains(r#""screen":"player""#), "unexpected: {r3}");

    let calls = media.calls();
    assert_eq!(calls.len(), 3, "unexpected calls: {calls:?}");
    let (g1, g2) = match (&calls[0], &calls[1], &calls[2]) {
        (
            MediaCall::LoadUrl { gen: g1, .. },
            MediaCall::StopNonblocking,
            MediaCall::LoadUrl { gen: g2, .. },
        ) => (*g1, *g2),
        other => panic!("expected [LoadUrl, StopNonblocking, LoadUrl], got: {other:?}"),
    };
    assert!(
        g2.0 > g1.0,
        "expected strictly greater PlaybackGen after Stop -> PlayPause: {g1:?} -> {g2:?}"
    );

    runtime.shutdown();
}

#[test]
fn play_back_playpause_issues_load_url_with_monotonic_gen() {
    let (_tmp, media, runtime) = start_runtime("back_playpause");
    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let r1 = send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    assert!(r1.contains(r#""screen":"player""#), "unexpected: {r1}");

    let r2 = send_cmd(&mut ws, r#"{"key":"Back"}"#, 2);
    assert!(r2.contains(r#""playback":"stopped""#), "unexpected: {r2}");

    let r3 = send_cmd(&mut ws, r#"{"key":"PlayPause"}"#, 3);
    assert!(r3.contains(r#""playback":"playing""#), "unexpected: {r3}");
    assert!(r3.contains(r#""screen":"player""#), "unexpected: {r3}");

    let calls = media.calls();
    assert_eq!(calls.len(), 3, "unexpected calls: {calls:?}");
    let (g1, g2) = match (&calls[0], &calls[1], &calls[2]) {
        (
            MediaCall::LoadUrl { gen: g1, .. },
            MediaCall::StopNonblocking,
            MediaCall::LoadUrl { gen: g2, .. },
        ) => (*g1, *g2),
        other => panic!("expected [LoadUrl, StopNonblocking, LoadUrl], got: {other:?}"),
    };
    assert!(
        g2.0 > g1.0,
        "expected strictly greater PlaybackGen after Back -> PlayPause: {g1:?} -> {g2:?}"
    );

    runtime.shutdown();
}

#[test]
fn play_stop_select_on_player_issues_load_url_with_monotonic_gen() {
    let (_tmp, media, runtime) = start_runtime("stop_select_player");
    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let r1 = send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    assert!(r1.contains(r#""playback":"playing""#), "unexpected: {r1}");

    let r2 = send_cmd(&mut ws, r#"{"key":"Stop"}"#, 2);
    assert!(r2.contains(r#""screen":"home""#), "unexpected: {r2}");
    assert!(r2.contains(r#""playback":"stopped""#), "unexpected: {r2}");

    // Navigate from Home -> Player (focus index 3) while playback remains stopped.
    send_cmd(&mut ws, r#"{"key":"Down"}"#, 3);
    send_cmd(&mut ws, r#"{"key":"Down"}"#, 4);
    send_cmd(&mut ws, r#"{"key":"Down"}"#, 5);
    let r_nav = send_cmd(&mut ws, r#"{"key":"Select"}"#, 6);
    assert!(r_nav.contains(r#""screen":"player""#), "unexpected: {r_nav}");
    assert!(r_nav.contains(r#""playback":"stopped""#), "unexpected: {r_nav}");

    let r_sel = send_cmd(&mut ws, r#"{"key":"Select"}"#, 7);
    assert!(r_sel.contains(r#""playback":"playing""#), "unexpected: {r_sel}");
    assert!(r_sel.contains(r#""screen":"player""#), "unexpected: {r_sel}");

    let calls = media.calls();
    assert_eq!(calls.len(), 3, "unexpected calls: {calls:?}");
    let (g1, g2) = match (&calls[0], &calls[1], &calls[2]) {
        (
            MediaCall::LoadUrl { gen: g1, .. },
            MediaCall::StopNonblocking,
            MediaCall::LoadUrl { gen: g2, .. },
        ) => (*g1, *g2),
        other => panic!("expected [LoadUrl, StopNonblocking, LoadUrl], got: {other:?}"),
    };
    assert!(
        g2.0 > g1.0,
        "expected strictly greater PlaybackGen after Stop -> Select(Player): {g1:?} -> {g2:?}"
    );

    runtime.shutdown();
}

#[test]
fn play_pause_playpause_resumes_with_set_paused_false() {
    let (_tmp, media, runtime) = start_runtime("pause_resume");
    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    let r_pause = send_cmd(&mut ws, r#"{"key":"PlayPause"}"#, 2);
    assert!(r_pause.contains(r#""playback":"paused""#), "unexpected: {r_pause}");
    let r_resume = send_cmd(&mut ws, r#"{"key":"PlayPause"}"#, 3);
    assert!(r_resume.contains(r#""playback":"playing""#), "unexpected: {r_resume}");

    let calls = media.calls();
    assert_eq!(calls.len(), 3, "unexpected calls: {calls:?}");
    assert!(matches!(calls[0], MediaCall::LoadUrl { .. }));
    assert_eq!(calls[1], MediaCall::SetPaused(true));
    assert_eq!(calls[2], MediaCall::SetPaused(false));

    runtime.shutdown();
}
struct FailingLoadMediaPort;

impl LiveMediaPort for FailingLoadMediaPort {
    fn load_url(&self, _url: &str, _gen: PlaybackGen) -> Result<(), String> {
        Err("bad url".to_owned())
    }

    fn set_paused(&self, _paused: bool) -> Result<(), String> {
        Ok(())
    }

    fn stop_nonblocking(&self) -> Result<(), String> {
        Ok(())
    }

    fn set_volume(&self, _volume: u8) -> Result<(), String> {
        Ok(())
    }

    fn set_muted(&self, _muted: bool) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn play_home_stops_playback_and_calls_stop_nonblocking() {
    let (_tmp, media, runtime) = start_runtime("play_home_stop");
    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let r1 = send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    assert!(r1.contains(r#""screen":"player""#), "unexpected: {r1}");
    assert!(r1.contains(r#""playback":"playing""#), "unexpected: {r1}");

    let r2 = send_cmd(&mut ws, r#"{"key":"Home"}"#, 2);
    assert!(r2.contains(r#""screen":"home""#), "unexpected: {r2}");
    assert!(r2.contains(r#""playback":"stopped""#), "unexpected: {r2}");

    let calls = media.calls();
    assert_eq!(calls.len(), 2, "unexpected calls: {calls:?}");
    assert!(matches!(calls[0], MediaCall::LoadUrl { .. }));
    assert_eq!(calls[1], MediaCall::StopNonblocking);

    runtime.shutdown();
}

#[test]
fn failed_load_url_returns_ws_error_and_rolls_back_playback_to_stopped() {
    let tmp = TempDir::new("failed_load_url");
    let media: Arc<dyn LiveMediaPort> = Arc::new(FailingLoadMediaPort);
    let cec: Arc<dyn CecInputPort> = Arc::new(FakeCecInput::unavailable("test"));
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(IdleEvdevInput);
    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        tmp.path(),
        None,
        media,
        cec,
        evdev,
        None,
    )
    .expect("start_with_backends");
    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let err_reply = send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    assert!(
        err_reply.contains(r#""type":"error""#),
        "expected error reply, got: {err_reply}"
    );
    assert!(
        err_reply.contains("bad url"),
        "expected error reason in reply, got: {err_reply}"
    );

    let state_reply = send_cmd(&mut ws, r#"{"key":"Up"}"#, 2);
    assert!(
        state_reply.contains(r#""type":"state""#),
        "expected state reply, got: {state_reply}"
    );
    assert!(
        state_reply.contains(r#""playback":"stopped""#),
        "expected rolled-back playback stopped, got: {state_reply}"
    );
    assert!(
        state_reply.contains(r#""screen":"home""#),
        "expected rolled-back screen home, got: {state_reply}"
    );

    runtime.shutdown();
}

#[test]
fn failed_load_url_repaints_home_frame_after_rollback() {
    let tmp = TempDir::new("failed_load_url_repaint");
    let media: Arc<dyn LiveMediaPort> = Arc::new(FailingLoadMediaPort);
    let cec: Arc<dyn CecInputPort> = Arc::new(FakeCecInput::unavailable("test"));
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(IdleEvdevInput);
    let presented = Arc::new(Mutex::new(Vec::<String>::new()));
    let hook_presented = Arc::clone(&presented);
    let on_present: Arc<dyn Fn(&str, u64) + Send + Sync> = Arc::new(move |screen, _frame_id| {
        hook_presented
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(screen.to_owned());
    });
    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        tmp.path(),
        None,
        media,
        cec,
        evdev,
        Some(on_present),
    )
    .expect("start_with_backends");
    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let err_reply = send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    assert!(
        err_reply.contains(r#""type":"error""#),
        "expected error reply, got: {err_reply}"
    );
    assert!(
        err_reply.contains("bad url"),
        "expected error reason in reply, got: {err_reply}"
    );

    let frames = presented.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(
        frames.last().map(String::as_str),
        Some("home"),
        "expected last presented frame to be rolled back to home, got: {frames:?}"
    );

    runtime.shutdown();
}

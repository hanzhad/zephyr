//! Failing test-writer acceptance tests for KA-7b: wiring real `libmpv.so.2` playback,
//! atomic `HA-01` stop ordering, and a stoppable `/dev/cec0` + `/dev/input` hardware
//! input poller thread into `LiveRuntime`.
//!
//! Locked API contract expected from `app` (`v2/crates/app/src/live.rs`, re-exported
//! from `v2/crates/app/src/lib.rs`):
//! - `pub trait LiveMediaPort: Send + Sync`
//!   - `fn load_url(&self, url: &str, gen: PlaybackGen) -> Result<(), String>;`
//!   - `fn set_paused(&self, paused: bool) -> Result<(), String>;`
//!   - `fn stop_nonblocking(&self) -> Result<(), String>;`
//!   - `fn set_volume(&self, volume: u8) -> Result<(), String>;`
//!   - `fn set_muted(&self, muted: bool) -> Result<(), String>;`
//! - `LiveRuntime::start_with_backends(`
//!     `bind_addr: &str,`
//!     `data_dir: &Path,`
//!     `fb_scanout: Option<LinuxFbScanout>,`
//!     `media: Arc<dyn LiveMediaPort>,`
//!     `cec: Arc<dyn CecInputPort>,`
//!     `evdev: Arc<dyn EvdevInputPort>,`
//!     `on_present: Option<Arc<dyn Fn(&str, u64) + Send + Sync>>,`
//!   `) -> Result<Self, AppError>`
//! - Existing `LiveRuntime::start(bind_addr, data_dir, fb_scanout)` remains intact.

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use app::{LiveMediaPort, LiveRuntime};
use contracts::common::{KeyCode, PlaybackGen};
use hal_cec::{CecError, CecInputPort, FakeCecInput};
use hal_input::EvdevInputPort;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("zephyr_ka7b_{label}_{pid}_{seq}"));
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
    event_log: Option<Arc<Mutex<Vec<String>>>>,
    notify: Option<mpsc::Sender<MediaCall>>,
}

impl RecordingMediaPort {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            event_log: None,
            notify: None,
        }
    }

    fn with_event_log(event_log: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            event_log: Some(event_log),
            notify: None,
        }
    }

    fn with_notifier(notify: mpsc::Sender<MediaCall>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            event_log: None,
            notify: Some(notify),
        }
    }

    fn record(&self, call: MediaCall) {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(call.clone());
        if let Some(ref tx) = self.notify {
            let _ = tx.send(call);
        }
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
        if let Some(ref log) = self.event_log {
            log.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("load_url".to_owned());
        }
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
        if let Some(ref log) = self.event_log {
            log.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("stop_nonblocking".to_owned());
        }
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

struct QueueCecInput {
    keys: Mutex<VecDeque<KeyCode>>,
}

impl QueueCecInput {
    fn new(keys: impl IntoIterator<Item = KeyCode>) -> Self {
        Self {
            keys: Mutex::new(keys.into_iter().collect()),
        }
    }
}

impl CecInputPort for QueueCecInput {
    fn poll_key(&self) -> Result<Option<KeyCode>, CecError> {
        Ok(self.keys.lock().unwrap_or_else(|e| e.into_inner()).pop_front())
    }
}

struct QueueEvdevInput {
    keys: Mutex<VecDeque<KeyCode>>,
}

impl QueueEvdevInput {
    fn new(keys: impl IntoIterator<Item = KeyCode>) -> Self {
        Self {
            keys: Mutex::new(keys.into_iter().collect()),
        }
    }
}

impl EvdevInputPort for QueueEvdevInput {
    fn next_key(&self) -> Option<KeyCode> {
        self.keys.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }
}

fn ws_connect(addr: SocketAddr) -> TcpStream {
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).expect("connect ws");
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
            stream.read_exact(&mut ext).expect("read 16-bit ws len");
            u16::from_be_bytes(ext) as usize
        }
        n => n as usize,
    };
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).expect("read ws payload");
    String::from_utf8(payload).expect("utf-8 ws payload")
}

fn send_cmd(ws: &mut TcpStream, payload: &str, step: u8) -> String {
    ws_send_masked_text(
        ws,
        payload,
        [0x10 + step, 0x20 + step, 0x30 + step, 0x40 + step],
    );
    ws_read_text(ws)
}

#[test]
fn play_and_select_call_load_url_with_monotonic_playback_gen() {
    let tmp = TempDir::new("play_gen");
    let media = Arc::new(RecordingMediaPort::new());
    let cec: Arc<dyn CecInputPort> = Arc::new(FakeCecInput::new());
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(QueueEvdevInput::new([]));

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

    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let r1 = send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    assert!(r1.contains(r#""playback":"playing""#), "unexpected: {r1}");

    let _ = send_cmd(&mut ws, r#"{"key":"Stop"}"#, 2);

    // Home (focus=0) -> Select -> Catalog -> Select -> Player (playable item).
    let r_cat = send_cmd(
        &mut ws,
        r#"{"protocol":{"version":1},"payload":{"HardwareKey":"Select"}}"#,
        3,
    );
    assert!(r_cat.contains(r#""screen":"catalog""#), "unexpected: {r_cat}");

    let r_play2 = send_cmd(
        &mut ws,
        r#"{"protocol":{"version":1},"payload":{"HardwareKey":"Select"}}"#,
        4,
    );
    assert!(r_play2.contains(r#""screen":"player""#), "unexpected: {r_play2}");
    assert!(r_play2.contains(r#""playback":"playing""#), "unexpected: {r_play2}");

    let _ = send_cmd(&mut ws, r#"{"key":"Stop"}"#, 5);
    let _ = send_cmd(&mut ws, r#"{"key":"Play"}"#, 6);

    let load_gens: Vec<PlaybackGen> = media
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            MediaCall::LoadUrl { gen, .. } => Some(gen),
            _ => None,
        })
        .collect();

    assert_eq!(
        load_gens.len(),
        3,
        "expected 3 load_url calls (Play, Select on Catalog, Play), got: {:?}",
        media.calls()
    );
    assert!(
        load_gens[0] < load_gens[1] && load_gens[1] < load_gens[2],
        "expected strictly monotonic PlaybackGen values, got: {load_gens:?}"
    );

    runtime.shutdown();
}

#[test]
fn pause_and_play_pause_call_set_paused() {
    let tmp = TempDir::new("pause");
    let media = Arc::new(RecordingMediaPort::new());
    let cec: Arc<dyn CecInputPort> = Arc::new(FakeCecInput::new());
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(QueueEvdevInput::new([]));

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

    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let _ = send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    let r_pause = send_cmd(&mut ws, r#"{"key":"Pause"}"#, 2);
    assert!(r_pause.contains(r#""playback":"paused""#), "unexpected: {r_pause}");

    let r_resume = send_cmd(
        &mut ws,
        r#"{"protocol":{"version":1},"payload":{"HardwareKey":"PlayPause"}}"#,
        3,
    );
    assert!(r_resume.contains(r#""playback":"playing""#), "unexpected: {r_resume}");

    let r_pause2 = send_cmd(
        &mut ws,
        r#"{"protocol":{"version":1},"payload":{"HardwareKey":"PlayPause"}}"#,
        4,
    );
    assert!(r_pause2.contains(r#""playback":"paused""#), "unexpected: {r_pause2}");

    let paused_calls: Vec<bool> = media
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            MediaCall::SetPaused(p) => Some(p),
            _ => None,
        })
        .collect();

    assert_eq!(
        paused_calls,
        vec![true, false, true],
        "expected Pause(true), PlayPause(false), PlayPause(true), got: {:?}",
        media.calls()
    );

    runtime.shutdown();
}

#[test]
fn volume_and_mute_commands_call_media_port() {
    let tmp = TempDir::new("volume");
    let media = Arc::new(RecordingMediaPort::new());
    let cec: Arc<dyn CecInputPort> = Arc::new(FakeCecInput::new());
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(QueueEvdevInput::new([]));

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

    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let r_set = send_cmd(
        &mut ws,
        r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":40}}}}"#,
        1,
    );
    assert!(r_set.contains(r#""volume":40"#), "unexpected: {r_set}");

    let r_up = send_cmd(
        &mut ws,
        r#"{"protocol":{"version":1},"payload":{"HardwareKey":"VolumeUp"}}"#,
        2,
    );
    assert!(r_up.contains(r#""volume":45"#), "unexpected: {r_up}");

    let r_down = send_cmd(
        &mut ws,
        r#"{"protocol":{"version":1},"payload":{"HardwareKey":"VolumeDown"}}"#,
        3,
    );
    assert!(r_down.contains(r#""volume":40"#), "unexpected: {r_down}");

    let r_mute_on = send_cmd(
        &mut ws,
        r#"{"protocol":{"version":1},"payload":{"HardwareKey":"Mute"}}"#,
        4,
    );
    assert!(r_mute_on.contains(r#""muted":true"#), "unexpected: {r_mute_on}");

    let r_mute_off = send_cmd(
        &mut ws,
        r#"{"protocol":{"version":1},"payload":{"HardwareKey":"Mute"}}"#,
        5,
    );
    assert!(r_mute_off.contains(r#""muted":false"#), "unexpected: {r_mute_off}");

    let calls = media.calls();
    let vol_calls: Vec<u8> = calls
        .iter()
        .filter_map(|c| match c {
            MediaCall::SetVolume(v) => Some(*v),
            _ => None,
        })
        .collect();
    let mute_calls: Vec<bool> = calls
        .iter()
        .filter_map(|c| match c {
            MediaCall::SetMuted(m) => Some(*m),
            _ => None,
        })
        .collect();

    assert_eq!(vol_calls, vec![40, 45, 40], "unexpected volume calls: {calls:?}");
    assert_eq!(mute_calls, vec![true, false], "unexpected mute calls: {calls:?}");

    runtime.shutdown();
}

#[test]
fn ha01_stop_from_player_presents_home_strictly_before_stop_nonblocking() {
    let tmp = TempDir::new("ha01_stop");
    let event_log = Arc::new(Mutex::new(Vec::<String>::new()));
    let media = Arc::new(RecordingMediaPort::with_event_log(Arc::clone(&event_log)));
    let cec: Arc<dyn CecInputPort> = Arc::new(FakeCecInput::new());
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(QueueEvdevInput::new([]));

    let hook_log = Arc::clone(&event_log);
    let on_present: Arc<dyn Fn(&str, u64) + Send + Sync> = Arc::new(move |screen, _frame_id| {
        hook_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("present:{screen}"));
    });

    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        tmp.path(),
        None,
        media.clone(),
        cec,
        evdev,
        Some(on_present),
    )
    .expect("start_with_backends");

    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let r_play = send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    assert!(r_play.contains(r#""screen":"player""#), "unexpected: {r_play}");

    event_log.lock().unwrap_or_else(|e| e.into_inner()).clear();

    let r_stop = send_cmd(&mut ws, r#"{"key":"Stop"}"#, 2);
    assert!(r_stop.contains(r#""screen":"home""#), "unexpected: {r_stop}");
    assert!(r_stop.contains(r#""playback":"stopped""#), "unexpected: {r_stop}");

    let events = event_log.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let present_home_idx = events
        .iter()
        .position(|e| e == "present:home")
        .unwrap_or_else(|| panic!("expected present:home in event log, got: {events:?}"));
    let stop_idx = events
        .iter()
        .position(|e| e == "stop_nonblocking")
        .unwrap_or_else(|| panic!("expected stop_nonblocking in event log, got: {events:?}"));

    assert!(
        present_home_idx < stop_idx,
        "HA-01 violation: TvScreen::Home must be presented strictly BEFORE stop_nonblocking(), got: {events:?}"
    );

    runtime.shutdown();
}

#[test]
fn ha01_back_from_player_presents_home_strictly_before_stop_nonblocking() {
    let tmp = TempDir::new("ha01_back");
    let event_log = Arc::new(Mutex::new(Vec::<String>::new()));
    let media = Arc::new(RecordingMediaPort::with_event_log(Arc::clone(&event_log)));
    let cec: Arc<dyn CecInputPort> = Arc::new(FakeCecInput::new());
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(QueueEvdevInput::new([]));

    let hook_log = Arc::clone(&event_log);
    let on_present: Arc<dyn Fn(&str, u64) + Send + Sync> = Arc::new(move |screen, _frame_id| {
        hook_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("present:{screen}"));
    });

    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        tmp.path(),
        None,
        media.clone(),
        cec,
        evdev,
        Some(on_present),
    )
    .expect("start_with_backends");

    let mut ws = ws_connect(runtime.local_addr().expect("local_addr"));

    let r_play = send_cmd(&mut ws, r#"{"key":"Play"}"#, 1);
    assert!(r_play.contains(r#""screen":"player""#), "unexpected: {r_play}");

    event_log.lock().unwrap_or_else(|e| e.into_inner()).clear();

    let r_back = send_cmd(
        &mut ws,
        r#"{"protocol":{"version":1},"payload":{"HardwareKey":"Back"}}"#,
        2,
    );
    assert!(r_back.contains(r#""screen":"home""#), "unexpected: {r_back}");
    assert!(r_back.contains(r#""playback":"stopped""#), "unexpected: {r_back}");

    let events = event_log.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let present_home_idx = events
        .iter()
        .position(|e| e == "present:home")
        .unwrap_or_else(|| panic!("expected present:home in event log, got: {events:?}"));
    let stop_idx = events
        .iter()
        .position(|e| e == "stop_nonblocking")
        .unwrap_or_else(|| panic!("expected stop_nonblocking in event log, got: {events:?}"));

    assert!(
        present_home_idx < stop_idx,
        "HA-01 violation: Back from Player must present TvScreen::Home strictly BEFORE stop_nonblocking(), got: {events:?}"
    );

    runtime.shutdown();
}

#[test]
fn hardware_input_poller_forwards_cec_and_evdev_keys_and_stops_on_shutdown() {
    let tmp = TempDir::new("input_poller");
    let (tx, rx) = mpsc::channel();
    let media = Arc::new(RecordingMediaPort::with_notifier(tx));
    let cec = Arc::new(QueueCecInput::new([KeyCode::VolumeUp]));
    let evdev = Arc::new(QueueEvdevInput::new([KeyCode::Mute]));

    let cec_port: Arc<dyn CecInputPort> = cec.clone();
    let evdev_port: Arc<dyn EvdevInputPort> = evdev.clone();

    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        tmp.path(),
        None,
        media.clone(),
        cec_port,
        evdev_port,
        None,
    )
    .expect("start_with_backends");

    let mut saw_vol_up = false;
    let mut saw_mute = false;
    for _ in 0..8 {
        if saw_vol_up && saw_mute {
            break;
        }
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(MediaCall::SetVolume(70)) => saw_vol_up = true,
            Ok(MediaCall::SetMuted(true)) => saw_mute = true,
            Ok(_) => {}
            Err(err) => panic!(
                "timed out waiting for hardware input poller (saw_vol_up={saw_vol_up}, saw_mute={saw_mute}): {err}"
            ),
        }
    }

    assert!(saw_vol_up, "expected CEC KeyCode::VolumeUp to call set_volume(70)");
    assert!(saw_mute, "expected evdev KeyCode::Mute to call set_muted(true)");

    runtime.shutdown();

    assert_eq!(
        Arc::strong_count(&cec),
        1,
        "hardware input poller must be joined and release CEC port on shutdown()"
    );
    assert_eq!(
        Arc::strong_count(&evdev),
        1,
        "hardware input poller must be joined and release evdev port on shutdown()"
    );
}

#[test]
fn cec_unavailable_error_does_not_stop_evdev_polling() {
    let tmp = TempDir::new("cec_unavail");
    let (tx, rx) = mpsc::channel();
    let media = Arc::new(RecordingMediaPort::with_notifier(tx));
    let cec: Arc<dyn CecInputPort> = Arc::new(FakeCecInput::unavailable("no /dev/cec0"));
    let evdev = Arc::new(QueueEvdevInput::new([KeyCode::Mute]));
    let evdev_port: Arc<dyn EvdevInputPort> = evdev.clone();

    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        tmp.path(),
        None,
        media.clone(),
        cec,
        evdev_port,
        None,
    )
    .expect("start_with_backends");

    let call = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("evdev key must still be polled when CEC returns Unavailable");
    assert_eq!(call, MediaCall::SetMuted(true));

    runtime.shutdown();

    assert_eq!(
        Arc::strong_count(&evdev),
        1,
        "hardware input poller must be joined and release evdev port on shutdown()"
    );
}

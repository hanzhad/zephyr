//! Failing `[test-writer]` integration tests for KA-7b1:
//! `LiveMediaPort` trait, `LiveRuntime::start_with_backends`, and stoppable
//! `/dev/cec0` & `/dev/input` hardware input poller loop.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app::{LiveMediaPort, LiveRuntime};
use contracts::common::{KeyCode, PlaybackGen};
use hal_cec::{CecError, CecInputPort, FakeCecInput};
use hal_input::EvdevInputPort;

const WAIT_TIMEOUT: Duration = Duration::from_secs(5);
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum MediaCall {
    LoadUrl { url: String, gen: PlaybackGen },
    SetPaused(bool),
    StopNonblocking,
    SetVolume(u8),
    SetMuted(bool),
}

#[derive(Default)]
struct RecordingMediaPort {
    calls: Mutex<Vec<MediaCall>>,
}

impl RecordingMediaPort {
    fn new() -> Self {
        Self::default()
    }

    fn calls(&self) -> Vec<MediaCall> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl LiveMediaPort for RecordingMediaPort {
    fn load_url(&self, url: &str, gen: PlaybackGen) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::LoadUrl {
                url: url.to_owned(),
                gen,
            });
        Ok(())
    }

    fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::SetPaused(paused));
        Ok(())
    }

    fn stop_nonblocking(&self) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::StopNonblocking);
        Ok(())
    }

    fn set_volume(&self, volume: u8) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::SetVolume(volume));
        Ok(())
    }

    fn set_muted(&self, muted: bool) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(MediaCall::SetMuted(muted));
        Ok(())
    }
}

struct QueueCecInput {
    queue: Mutex<VecDeque<KeyCode>>,
    polled: AtomicBool,
    first_poll_tx: Mutex<Option<mpsc::Sender<()>>>,
}

impl QueueCecInput {
    fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            polled: AtomicBool::new(false),
            first_poll_tx: Mutex::new(None),
        }
    }

    fn with_poll_notifier(tx: mpsc::Sender<()>) -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            polled: AtomicBool::new(false),
            first_poll_tx: Mutex::new(Some(tx)),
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
        if !self.polled.swap(true, Ordering::SeqCst) {
            if let Some(tx) = self
                .first_poll_tx
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                let _ = tx.send(());
            }
        }
        Ok(self
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front())
    }
}

struct QueueEvdevInput {
    queue: Mutex<VecDeque<KeyCode>>,
    polled: AtomicBool,
    first_poll_tx: Mutex<Option<mpsc::Sender<()>>>,
}

impl QueueEvdevInput {
    fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            polled: AtomicBool::new(false),
            first_poll_tx: Mutex::new(None),
        }
    }

    fn with_poll_notifier(tx: mpsc::Sender<()>) -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            polled: AtomicBool::new(false),
            first_poll_tx: Mutex::new(Some(tx)),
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
        if !self.polled.swap(true, Ordering::SeqCst) {
            if let Some(tx) = self
                .first_poll_tx
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                let _ = tx.send(());
            }
        }
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
    }
}

fn make_present_channel() -> (
    Arc<dyn Fn(&str, u64) + Send + Sync>,
    mpsc::Receiver<(String, u64)>,
) {
    let (tx, rx) = mpsc::channel();
    let cb: Arc<dyn Fn(&str, u64) + Send + Sync> = Arc::new(move |screen, frames| {
        let _ = tx.send((screen.to_owned(), frames));
    });
    (cb, rx)
}

fn wait_for_screen(
    rx: &mpsc::Receiver<(String, u64)>,
    expected_screen: &str,
    min_frame: u64,
) -> (String, u64) {
    loop {
        let (screen, frames) = rx
            .recv_timeout(WAIT_TIMEOUT)
            .unwrap_or_else(|err| panic!("timed out waiting for screen '{expected_screen}': {err}"));
        if screen == expected_screen && frames > min_frame {
            return (screen, frames);
        }
    }
}

fn assert_send_sync<T: Send + Sync + ?Sized>() {}

#[test]
fn live_media_port_trait_and_start_with_backends_signature() {
    assert_send_sync::<dyn LiveMediaPort>();

    let recorder = Arc::new(RecordingMediaPort::new());
    let media_dyn: Arc<dyn LiveMediaPort> = Arc::clone(&recorder) as Arc<dyn LiveMediaPort>;

    media_dyn
        .load_url("https://example.invalid/stream.m3u8", PlaybackGen(7))
        .expect("load_url should succeed");
    media_dyn.set_paused(true).expect("set_paused should succeed");
    media_dyn
        .stop_nonblocking()
        .expect("stop_nonblocking should succeed");
    media_dyn.set_volume(42).expect("set_volume should succeed");
    media_dyn.set_muted(true).expect("set_muted should succeed");

    assert_eq!(
        recorder.calls(),
        vec![
            MediaCall::LoadUrl {
                url: "https://example.invalid/stream.m3u8".to_owned(),
                gen: PlaybackGen(7),
            },
            MediaCall::SetPaused(true),
            MediaCall::StopNonblocking,
            MediaCall::SetVolume(42),
            MediaCall::SetMuted(true),
        ]
    );

    let dir_backends = TempDirGuard::new("ka7b1-backends");
    let cec: Arc<dyn CecInputPort> = Arc::new(QueueCecInput::new());
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(QueueEvdevInput::new());
    let (on_present, _rx) = make_present_channel();

    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        dir_backends.path(),
        None,
        media_dyn,
        cec,
        evdev,
        Some(on_present),
    )
    .expect("start_with_backends should succeed");
    assert!(runtime.presented_frames() >= 1);
    runtime.shutdown();

    // Existing 3-argument LiveRuntime::start signature must remain intact.
    let dir_default = TempDirGuard::new("ka7b1-default-start");
    let default_runtime = LiveRuntime::start("127.0.0.1:0", dir_default.path(), None)
        .expect("default LiveRuntime::start should remain available");
    assert!(default_runtime.presented_frames() >= 1);
    default_runtime.shutdown();
}

#[test]
fn hw_input_poller_forwards_cec_keys_and_presents_frames() {
    let dir = TempDirGuard::new("ka7b1-cec");
    let media: Arc<dyn LiveMediaPort> = Arc::new(RecordingMediaPort::new());
    let cec_impl = Arc::new(QueueCecInput::new());
    let cec: Arc<dyn CecInputPort> = Arc::clone(&cec_impl) as Arc<dyn CecInputPort>;
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(QueueEvdevInput::new());
    let (on_present, present_rx) = make_present_channel();

    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        dir.path(),
        None,
        media,
        cec,
        evdev,
        Some(on_present),
    )
    .expect("start_with_backends should succeed");
    let frames_before = runtime.presented_frames();

    // Home focus=0 -> Down (focus=1) -> Select (Search screen).
    cec_impl.push_key(KeyCode::Down);
    cec_impl.push_key(KeyCode::Select);

    let (screen, frames_after) = wait_for_screen(&present_rx, "search", frames_before);
    assert_eq!(screen, "search");
    assert!(frames_after > frames_before);
    assert!(runtime.presented_frames() >= frames_after);

    runtime.shutdown();
}

#[test]
fn hw_input_poller_forwards_evdev_keys_and_presents_frames() {
    let dir = TempDirGuard::new("ka7b1-evdev");
    let media: Arc<dyn LiveMediaPort> = Arc::new(RecordingMediaPort::new());
    let cec: Arc<dyn CecInputPort> = Arc::new(QueueCecInput::new());
    let evdev_impl = Arc::new(QueueEvdevInput::new());
    let evdev: Arc<dyn EvdevInputPort> = Arc::clone(&evdev_impl) as Arc<dyn EvdevInputPort>;
    let (on_present, present_rx) = make_present_channel();

    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        dir.path(),
        None,
        media,
        cec,
        evdev,
        Some(on_present),
    )
    .expect("start_with_backends should succeed");
    let frames_before = runtime.presented_frames();

    // Home focus=0 -> Select (Catalog screen).
    evdev_impl.push_key(KeyCode::Select);
    let (catalog_screen, catalog_frame) = wait_for_screen(&present_rx, "catalog", frames_before);
    assert_eq!(catalog_screen, "catalog");

    // Back returns to Home screen with another presented frame.
    evdev_impl.push_key(KeyCode::Back);
    let (home_screen, home_frame) = wait_for_screen(&present_rx, "home", catalog_frame);
    assert_eq!(home_screen, "home");
    assert!(home_frame > catalog_frame);

    runtime.shutdown();
}

#[test]
fn hw_input_poller_tolerates_cec_unavailable_and_keeps_polling_evdev() {
    let dir = TempDirGuard::new("ka7b1-cec-unavail");
    let media: Arc<dyn LiveMediaPort> = Arc::new(RecordingMediaPort::new());
    let cec: Arc<dyn CecInputPort> = Arc::new(FakeCecInput::unavailable("/dev/cec0 absent"));
    let evdev_impl = Arc::new(QueueEvdevInput::new());
    let evdev: Arc<dyn EvdevInputPort> = Arc::clone(&evdev_impl) as Arc<dyn EvdevInputPort>;
    let (on_present, present_rx) = make_present_channel();

    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        dir.path(),
        None,
        media,
        cec,
        evdev,
        Some(on_present),
    )
    .expect("start_with_backends must tolerate CecError::Unavailable");
    let frames_before = runtime.presented_frames();

    evdev_impl.push_key(KeyCode::Select);
    let (screen, frames_after) = wait_for_screen(&present_rx, "catalog", frames_before);
    assert_eq!(screen, "catalog");
    assert!(frames_after > frames_before);

    runtime.shutdown();
}

#[test]
fn hw_input_poller_handles_interleaved_cec_and_evdev_keys() {
    let dir = TempDirGuard::new("ka7b1-interleaved");
    let media: Arc<dyn LiveMediaPort> = Arc::new(RecordingMediaPort::new());
    let cec_impl = Arc::new(QueueCecInput::new());
    let cec: Arc<dyn CecInputPort> = Arc::clone(&cec_impl) as Arc<dyn CecInputPort>;
    let evdev_impl = Arc::new(QueueEvdevInput::new());
    let evdev: Arc<dyn EvdevInputPort> = Arc::clone(&evdev_impl) as Arc<dyn EvdevInputPort>;
    let (on_present, present_rx) = make_present_channel();

    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        dir.path(),
        None,
        media,
        cec,
        evdev,
        Some(on_present),
    )
    .expect("start_with_backends should succeed");
    let frames_before = runtime.presented_frames();

    // First move focus from 0 -> 1 via CEC Down and wait for that frame to present.
    cec_impl.push_key(KeyCode::Down);
    let (_, after_down_frame) = wait_for_screen(&present_rx, "home", frames_before);

    // Then select focus=1 via evdev Select -> Search screen.
    evdev_impl.push_key(KeyCode::Select);
    let (screen, after_select_frame) = wait_for_screen(&present_rx, "search", after_down_frame);
    assert_eq!(screen, "search");
    assert!(after_select_frame > after_down_frame);

    runtime.shutdown();
}

#[test]
fn hw_input_poller_joins_cleanly_on_shutdown() {
    let dir = TempDirGuard::new("ka7b1-shutdown-join");
    let media: Arc<dyn LiveMediaPort> = Arc::new(RecordingMediaPort::new());
    let (cec_tx, cec_rx) = mpsc::channel();
    let (evdev_tx, evdev_rx) = mpsc::channel();
    let cec: Arc<dyn CecInputPort> = Arc::new(QueueCecInput::with_poll_notifier(cec_tx));
    let evdev: Arc<dyn EvdevInputPort> = Arc::new(QueueEvdevInput::with_poll_notifier(evdev_tx));

    let runtime = LiveRuntime::start_with_backends(
        "127.0.0.1:0",
        dir.path(),
        None,
        Arc::clone(&media),
        Arc::clone(&cec),
        Arc::clone(&evdev),
        None,
    )
    .expect("start_with_backends should succeed");

    // Ensure the poller thread actually started and polled both backends before shutting down.
    cec_rx
        .recv_timeout(WAIT_TIMEOUT)
        .expect("hw-input poller should poll CecInputPort");
    evdev_rx
        .recv_timeout(WAIT_TIMEOUT)
        .expect("hw-input poller should poll EvdevInputPort");

    runtime.shutdown();

    assert_eq!(
        Arc::strong_count(&media),
        1,
        "media Arc must have no leaked references after shutdown"
    );
    assert_eq!(
        Arc::strong_count(&cec),
        1,
        "cec Arc must be dropped when hw-input poller joins on shutdown"
    );
    assert_eq!(
        Arc::strong_count(&evdev),
        1,
        "evdev Arc must be dropped when hw-input poller joins on shutdown"
    );
}

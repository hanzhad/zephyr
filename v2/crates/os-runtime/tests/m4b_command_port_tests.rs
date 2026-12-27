//! Acceptance tests for `M4b` `OsCommandPort` implementation on `OsRuntime`:
//! monotonic generation fencing, zero silently dropped `PlaySpec` fields,
//! bounded FIFO command queue (`MAX_QUEUED_COMMANDS = 256`), and causal FIFO
//! `drain_commands(&mut self) -> Result<usize, OsRuntimeError>`.
//!
//! Offline only. Zero `#[ignore]`, zero `.skip(`, zero `Instant`/`elapsed()`.

use std::sync::{Arc, Mutex};

use audio::{AudioOutput, AudioRouter};
use compositor::{Compositor, CompositorMode};
use contracts::common::{DeviceId, RectU32};
use contracts::display::{SurfaceError, ViewportSpec};
use contracts::os::{AudioError, AudioOutputKind, AudioRoute};
use display::{DisplayOutput, VideoInteropToken};
use hal_cec::FakeCecInput;
use hal_input::FakeEvdevInput;
use hal_wifi::{FakeWifiStatus, NetworkStatus};
use kernel_ports::{OsCommandPort, PlaySpec, PortError};
use os_runtime::OsRuntime;
use player_mpv::{MpvDriver, MpvError, MpvPlayer, PlaybackState};

const MAX_QUEUED_COMMANDS: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
enum RecordedOp {
    LoadFile(String),
    SetPaused(bool),
    SeekMs(u64),
    Stop,
    StopNonblocking,
    ReleaseVideoHandle,
    PresentUiOnly,
}

struct DisplayState {
    viewport: ViewportSpec,
    ops: Arc<Mutex<Vec<RecordedOp>>>,
}

#[derive(Clone)]
struct RecordingDisplay {
    state: Arc<Mutex<DisplayState>>,
}

impl RecordingDisplay {
    fn new(ops: Arc<Mutex<Vec<RecordedOp>>>) -> Self {
        Self {
            state: Arc::new(Mutex::new(DisplayState {
                viewport: ViewportSpec {
                    width: 1280,
                    height: 720,
                    surface_epoch: 1,
                },
                ops,
            })),
        }
    }
}

impl DisplayOutput for RecordingDisplay {
    fn viewport(&self) -> ViewportSpec {
        self.state.lock().expect("display lock").viewport
    }

    fn present_frame(
        &self,
        _epoch: u64,
        mode: CompositorMode,
        _dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        if mode == CompositorMode::UiOnly && interop.is_none() {
            self.state
                .lock()
                .expect("display lock")
                .ops
                .lock()
                .expect("ops lock")
                .push(RecordedOp::PresentUiOnly);
        }
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        let mut state = self.state.lock().expect("display lock");
        state.viewport.surface_epoch = new_epoch;
        state.viewport
    }
}

struct RecordingDriver {
    ops: Arc<Mutex<Vec<RecordedOp>>>,
}

impl RecordingDriver {
    fn new(ops: Arc<Mutex<Vec<RecordedOp>>>) -> Self {
        Self { ops }
    }
}

impl MpvDriver for RecordingDriver {
    fn load_file(&mut self, url: &str) -> Result<(), MpvError> {
        self.ops
            .lock()
            .expect("ops lock")
            .push(RecordedOp::LoadFile(url.to_string()));
        Ok(())
    }

    fn set_paused(&mut self, paused: bool) -> Result<(), MpvError> {
        self.ops
            .lock()
            .expect("ops lock")
            .push(RecordedOp::SetPaused(paused));
        Ok(())
    }

    fn seek_ms(&mut self, position_ms: u64) -> Result<(), MpvError> {
        self.ops
            .lock()
            .expect("ops lock")
            .push(RecordedOp::SeekMs(position_ms));
        Ok(())
    }

    fn set_volume(&mut self, _volume: u8) -> Result<(), MpvError> {
        Ok(())
    }

    fn set_muted(&mut self, _muted: bool) -> Result<(), MpvError> {
        Ok(())
    }

    fn stop(&mut self) -> Result<(), MpvError> {
        self.ops.lock().expect("ops lock").push(RecordedOp::Stop);
        Ok(())
    }

    fn stop_nonblocking(&mut self) -> Result<(), MpvError> {
        self.ops
            .lock()
            .expect("ops lock")
            .push(RecordedOp::StopNonblocking);
        Ok(())
    }

    fn release_video_handle(&mut self) -> Result<(), MpvError> {
        self.ops
            .lock()
            .expect("ops lock")
            .push(RecordedOp::ReleaseVideoHandle);
        Ok(())
    }
}

struct FakeAudioOutput {
    route: AudioRoute,
}

impl FakeAudioOutput {
    fn hdmi() -> Self {
        Self {
            route: AudioRoute {
                kind: AudioOutputKind::Hdmi,
                device_id: DeviceId("hdmi0".to_string()),
                label: "HDMI".to_string(),
            },
        }
    }
}

impl AudioOutput for FakeAudioOutput {
    fn route(&self) -> AudioRoute {
        self.route.clone()
    }

    fn is_available(&self) -> bool {
        true
    }

    fn open(&mut self) -> Result<(), AudioError> {
        Ok(())
    }

    fn set_volume(&mut self, _volume: u8) -> Result<(), AudioError> {
        Ok(())
    }

    fn set_muted(&mut self, _muted: bool) -> Result<(), AudioError> {
        Ok(())
    }
}

type TestRuntime =
    OsRuntime<RecordingDisplay, RecordingDriver, FakeCecInput, FakeEvdevInput, FakeWifiStatus>;

fn build_runtime() -> (TestRuntime, Arc<Mutex<Vec<RecordedOp>>>) {
    let ops = Arc::new(Mutex::new(Vec::new()));
    let compositor = Compositor::new(RecordingDisplay::new(Arc::clone(&ops)));
    let mut audio = AudioRouter::new(vec![Box::new(FakeAudioOutput::hdmi())]);
    audio.select_best().expect("hdmi audio should open");
    let player = MpvPlayer::new(RecordingDriver::new(Arc::clone(&ops)));
    let runtime = OsRuntime::new(
        compositor,
        audio,
        player,
        FakeCecInput::new(),
        FakeEvdevInput::new(),
        FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None }),
    );
    (runtime, ops)
}

fn play_spec(gen: u64, url: &str) -> PlaySpec {
    PlaySpec {
        gen,
        url: url.to_string(),
        start_position_sec: None,
        headers: Vec::new(),
    }
}

#[test]
fn play_rejects_stale_and_equal_gen_and_keeps_active_gen() {
    let (runtime, _ops) = build_runtime();
    let port: &dyn OsCommandPort = &runtime;

    port.play(play_spec(5, "https://example.invalid/five.m3u8"))
        .expect("initial play(5) must succeed");
    assert_eq!(runtime.active_gen(), Some(5));

    let err_stale = port
        .play(play_spec(3, "https://example.invalid/three.m3u8"))
        .expect_err("play(3) after play(5) must be rejected");
    assert!(matches!(err_stale, PortError::Rejected { .. }));
    assert_eq!(runtime.active_gen(), Some(5));

    let err_eq = port
        .play(play_spec(5, "https://example.invalid/five-dup.m3u8"))
        .expect_err("play(5) after play(5) must be rejected");
    assert!(matches!(err_eq, PortError::Rejected { .. }));
    assert_eq!(runtime.active_gen(), Some(5));

    port.play(play_spec(6, "https://example.invalid/six.m3u8"))
        .expect("play(6) after play(5) must succeed");
    assert_eq!(runtime.active_gen(), Some(6));
}

#[test]
fn play_rejects_non_empty_headers_at_enqueue_without_mutating_gen() {
    let (runtime, ops) = build_runtime();
    let port: &dyn OsCommandPort = &runtime;

    let spec = PlaySpec {
        gen: 10,
        url: "https://example.invalid/protected.m3u8".to_string(),
        start_position_sec: None,
        headers: vec![("Authorization".to_string(), "Bearer secret".to_string())],
    };

    let err = port
        .play(spec)
        .expect_err("non-empty headers must be rejected at enqueue");
    assert!(matches!(err, PortError::Rejected { .. }));
    assert_eq!(runtime.active_gen(), None);
    assert!(ops.lock().expect("ops lock").is_empty());

    // Rejected play(10) must not advance max_seen_gen.
    port.play(play_spec(5, "https://example.invalid/plain.m3u8"))
        .expect("play(5) must succeed because rejected play(10) did not advance max_seen_gen");
    assert_eq!(runtime.active_gen(), Some(5));
}

#[test]
fn play_applies_start_position_sec_via_seek_ms_on_drain() {
    let (mut runtime, ops) = build_runtime();

    let spec = PlaySpec {
        gen: 1,
        url: "https://example.invalid/movie.m3u8".to_string(),
        start_position_sec: Some(30),
        headers: Vec::new(),
    };
    OsCommandPort::play(&runtime, spec).expect("play(1) should enqueue");
    assert!(ops.lock().expect("ops lock").is_empty());

    let applied = runtime.drain_commands().expect("drain should succeed");
    assert_eq!(applied, 1);

    let recorded = ops.lock().expect("ops lock").clone();
    assert_eq!(
        recorded,
        vec![
            RecordedOp::LoadFile("https://example.invalid/movie.m3u8".to_string()),
            RecordedOp::SeekMs(30_000),
        ]
    );
}

#[test]
fn bounded_queue_returns_full_before_mutating_active_or_max_seen_gen() {
    let (mut runtime, _ops) = build_runtime();

    OsCommandPort::play(&runtime, play_spec(1, "https://example.invalid/first.m3u8"))
        .expect("play(1) should enqueue");
    for sec in 1..MAX_QUEUED_COMMANDS {
        OsCommandPort::seek(&runtime, 1, sec as u64).expect("seek should fit within queue bound");
    }

    let err = OsCommandPort::play(&runtime, play_spec(999, "https://example.invalid/overflow.m3u8"))
        .expect_err("enqueueing past MAX_QUEUED_COMMANDS must return PortError::Full");
    assert_eq!(err, PortError::Full);
    assert_eq!(runtime.active_gen(), Some(1));

    // After draining, play(2) must still succeed because overflow play(999) did not mutate max_seen_gen.
    let _ = runtime.drain_commands().expect("drain should succeed");
    OsCommandPort::play(&runtime, play_spec(2, "https://example.invalid/second.m3u8"))
        .expect("play(2) must succeed because full-queue rejection did not advance max_seen_gen");
    assert_eq!(runtime.active_gen(), Some(2));
}

#[test]
fn drain_commands_executes_play_pause_seek_stop_in_causal_fifo_order() {
    let (mut runtime, ops) = build_runtime();

    OsCommandPort::play(&runtime, play_spec(1, "https://example.invalid/live.m3u8"))
        .expect("play(1) should enqueue");
    OsCommandPort::pause(&runtime, 1).expect("pause(1) should enqueue");
    OsCommandPort::seek(&runtime, 1, 30).expect("seek(1, 30) should enqueue");
    OsCommandPort::stop(&runtime, 1).expect("stop(1) should enqueue");

    assert!(ops.lock().expect("ops lock").is_empty());

    let applied = runtime.drain_commands().expect("drain should succeed");
    assert_eq!(applied, 4);

    let recorded = ops.lock().expect("ops lock").clone();
    assert_eq!(
        recorded,
        vec![
            RecordedOp::LoadFile("https://example.invalid/live.m3u8".to_string()),
            RecordedOp::SetPaused(true),
            RecordedOp::SeekMs(30_000),
            RecordedOp::PresentUiOnly,
            RecordedOp::StopNonblocking,
            RecordedOp::ReleaseVideoHandle,
        ]
    );
    assert_eq!(runtime.compositor().mode(), CompositorMode::UiOnly);
    assert_eq!(runtime.player().state(), PlaybackState::Idle);
}

#[test]
fn drain_commands_skips_stale_commands_without_calling_driver() {
    let (mut runtime, ops) = build_runtime();

    OsCommandPort::play(&runtime, play_spec(1, "https://example.invalid/one.m3u8"))
        .expect("play(1) should enqueue");
    assert_eq!(runtime.drain_commands().expect("drain should succeed"), 1);
    ops.lock().expect("ops lock").clear();

    // All mismatched expected_gen commands must be skipped without touching the driver.
    OsCommandPort::pause(&runtime, 99).expect("pause(99) should enqueue");
    OsCommandPort::resume(&runtime, 99).expect("resume(99) should enqueue");
    OsCommandPort::seek(&runtime, 99, 12).expect("seek(99, 12) should enqueue");
    OsCommandPort::stop(&runtime, 99).expect("stop(99) should enqueue");

    let applied_stale = runtime.drain_commands().expect("drain should succeed");
    assert_eq!(applied_stale, 0);
    assert!(ops.lock().expect("ops lock").is_empty());

    // Mixed batch: only commands matching the live player generation execute.
    OsCommandPort::play(&runtime, play_spec(10, "https://example.invalid/ten.m3u8"))
        .expect("play(10) should enqueue");
    OsCommandPort::pause(&runtime, 5).expect("stale pause(5) should enqueue");
    OsCommandPort::seek(&runtime, 10, 45).expect("seek(10, 45) should enqueue");
    OsCommandPort::stop(&runtime, 5).expect("stale stop(5) should enqueue");

    let applied_mixed = runtime.drain_commands().expect("drain should succeed");
    assert_eq!(applied_mixed, 2);
    assert_eq!(
        ops.lock().expect("ops lock").clone(),
        vec![
            RecordedOp::LoadFile("https://example.invalid/ten.m3u8".to_string()),
            RecordedOp::SeekMs(45_000),
        ]
    );
}
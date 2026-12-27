//! [test-writer] Executable tests for M4 `os-runtime`:
//! - `OsRuntime` implements `kernel_ports::OsCommandPort` (`Send + Sync`).
//! - Atomic HA-01 exit order on `stop_playback(true)`:
//!     `compositor.set_mode(CompositorMode::UiOnly)`
//!     -> `display.present_frame(..., CompositorMode::UiOnly, ..., None)`
//!     -> `player.stop_nonblocking()`.
//! - Audio route-loss hot-switch (`HDMI -> Jack -> Null`) pushes the new device
//!   string via `player.set_audio_device(...)` without stopping playback.
//! - `SystemTelemetryPort` stub (`StubSystemTelemetry`) returns a valid snapshot
//!   without spawning subprocesses.
//!
//! Expected public contract:
//! 1. `v2/crates/os-runtime/Cargo.toml`:
//!    Add dependency `kernel-ports = { path = "../kernel-ports" }`.
//! 2. `v2/crates/player-mpv/src/lib.rs`:
//!    Add default methods on `MpvDriver`:
//!    - `fn stop_nonblocking(&mut self) -> Result<(), MpvError> { self.stop() }`
//!    - `fn set_audio_device(&mut self, _device: &str) -> Result<(), MpvError> { Ok(()) }`
//!    Add forwarding methods on `MpvPlayer<D>`:
//!    - `pub fn stop_nonblocking(&mut self) -> Result<(), MpvError>`
//!    - `pub fn set_audio_device(&mut self, device: &str) -> Result<(), MpvError>`
//! 3. `v2/crates/os-runtime/src/lib.rs`:
//!    - `impl<D, P, C, I, W> OsCommandPort for OsRuntime<D, P, C, I, W>`
//!      where `D: DisplayOutput`, `P: MpvDriver + Send + Sync`,
//!      `C: CecInputPort`, `I: EvdevInputPort`, `W: WifiStatusPort`.
//!    - `pub fn stop_playback(&mut self, immediate_ui_only: bool) -> Result<(), MpvError>`
//!    - `pub fn handle_audio_route_lost(&mut self, reason: impl Into<String>) -> Result<Vec<OsEvent>, OsRuntimeError>`
//!    - `pub struct TelemetrySnapshot { pub mem_available_bytes: u64, pub cpu_temp_millic: i32, pub throttled_flags: u32 }`
//!    - `pub trait SystemTelemetryPort: Send + Sync { fn snapshot(&self) -> TelemetrySnapshot; }`
//!    - `pub struct StubSystemTelemetry;` implementing `SystemTelemetryPort` + `Default` + `Clone` + `Copy`.
//!

use std::sync::{Arc, Mutex};

use audio::{AudioOutput, AudioRouter, NullAudioOutput};
use compositor::{Compositor, CompositorMode};
use contracts::common::{DeviceId, RectU32};
use contracts::display::{SurfaceError, ViewportSpec};
use contracts::os::{AudioError, AudioOutputKind, AudioRoute, OsEvent};
use display::{DisplayOutput, VideoInteropToken};
use hal_cec::FakeCecInput;
use hal_input::FakeEvdevInput;
use hal_wifi::{FakeWifiStatus, NetworkStatus};
use kernel_ports::{OsCommandPort, PlaySpec};
use os_runtime::{OsRuntime, StubSystemTelemetry, SystemTelemetryPort};
use player_mpv::{MpvDriver, MpvError, MpvPlayer, PlaybackState};

#[derive(Debug, Clone, PartialEq, Eq)]
enum RuntimeCall {
    PresentFrame {
        mode: CompositorMode,
        has_interop: bool,
    },
    PlayerStopNonblocking,
    PlayerStop,
    PlayerReleaseVideoHandle,
    PlayerSetAudioDevice(String),
}

#[derive(Clone)]
struct LoggingDisplayOutput {
    viewport: ViewportSpec,
    log: Arc<Mutex<Vec<RuntimeCall>>>,
}

impl LoggingDisplayOutput {
    fn new(width: u32, height: u32, surface_epoch: u64, log: Arc<Mutex<Vec<RuntimeCall>>>) -> Self {
        Self {
            viewport: ViewportSpec {
                width,
                height,
                surface_epoch,
            },
            log,
        }
    }
}

impl DisplayOutput for LoggingDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        self.viewport
    }

    fn present_frame(
        &self,
        _epoch: u64,
        mode: CompositorMode,
        _dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        self.log.lock().expect("log lock").push(RuntimeCall::PresentFrame {
            mode,
            has_interop: interop.is_some(),
        });
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        ViewportSpec {
            surface_epoch: new_epoch,
            ..self.viewport
        }
    }
}

#[derive(Clone)]
struct LoggingMpvDriver {
    log: Arc<Mutex<Vec<RuntimeCall>>>,
}

impl LoggingMpvDriver {
    fn new(log: Arc<Mutex<Vec<RuntimeCall>>>) -> Self {
        Self { log }
    }
}

impl MpvDriver for LoggingMpvDriver {
    fn load_file(&mut self, _url: &str) -> Result<(), MpvError> {
        Ok(())
    }

    fn set_paused(&mut self, _paused: bool) -> Result<(), MpvError> {
        Ok(())
    }

    fn seek_ms(&mut self, _position_ms: u64) -> Result<(), MpvError> {
        Ok(())
    }

    fn set_volume(&mut self, _volume: u8) -> Result<(), MpvError> {
        Ok(())
    }

    fn set_muted(&mut self, _muted: bool) -> Result<(), MpvError> {
        Ok(())
    }

    fn stop(&mut self) -> Result<(), MpvError> {
        self.log.lock().expect("log lock").push(RuntimeCall::PlayerStop);
        Ok(())
    }

    fn stop_nonblocking(&mut self) -> Result<(), MpvError> {
        self.log
            .lock()
            .expect("log lock")
            .push(RuntimeCall::PlayerStopNonblocking);
        Ok(())
    }

    fn set_audio_device(&mut self, device: &str) -> Result<(), MpvError> {
        self.log
            .lock()
            .expect("log lock")
            .push(RuntimeCall::PlayerSetAudioDevice(device.to_string()));
        Ok(())
    }

    fn release_video_handle(&mut self) -> Result<(), MpvError> {
        self.log
            .lock()
            .expect("log lock")
            .push(RuntimeCall::PlayerReleaseVideoHandle);
        Ok(())
    }
}

struct FakeAudioOutput {
    route: AudioRoute,
    available: bool,
}

impl FakeAudioOutput {
    fn new(kind: AudioOutputKind, id: &str, available: bool) -> Self {
        Self {
            route: AudioRoute {
                kind,
                device_id: DeviceId(id.to_string()),
                label: id.to_string(),
            },
            available,
        }
    }
}

impl AudioOutput for FakeAudioOutput {
    fn route(&self) -> AudioRoute {
        self.route.clone()
    }

    fn is_available(&self) -> bool {
        self.available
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

type TestOsRuntime = OsRuntime<
    LoggingDisplayOutput,
    LoggingMpvDriver,
    FakeCecInput,
    FakeEvdevInput,
    FakeWifiStatus,
>;

fn build_logging_runtime() -> (TestOsRuntime, Arc<Mutex<Vec<RuntimeCall>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let display = LoggingDisplayOutput::new(1920, 1080, 1, Arc::clone(&log));
    let compositor = Compositor::new(display);

    let hdmi = FakeAudioOutput::new(AudioOutputKind::Hdmi, "alsa/plughw:CARD=vc4hdmi0", true);
    let jack = FakeAudioOutput::new(AudioOutputKind::Jack, "alsa/plughw:CARD=Headphones", true);
    let null = NullAudioOutput::new();
    let mut audio = AudioRouter::new(vec![Box::new(hdmi), Box::new(jack), Box::new(null)]);
    audio.select_best().expect("hdmi route should be selected");

    let player = MpvPlayer::new(LoggingMpvDriver::new(Arc::clone(&log)));
    let runtime = OsRuntime::new(
        compositor,
        audio,
        player,
        FakeCecInput::new(),
        FakeEvdevInput::new(),
        FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None }),
    );
    (runtime, log)
}

fn assert_os_command_port<T: OsCommandPort + Send + Sync>() {}

#[test]
fn os_runtime_implements_os_command_port() {
    assert_os_command_port::<TestOsRuntime>();

    let (runtime, _log) = build_logging_runtime();
    let port: &dyn OsCommandPort = &runtime;

    port.play(PlaySpec {
        gen: 1,
        url: "https://example.invalid/live.m3u8".to_string(),
        start_position_sec: None,
        headers: Vec::new(),
    })
    .expect("play via OsCommandPort should succeed");

    port.pause(1).expect("pause via OsCommandPort should succeed");
    port.resume(1).expect("resume via OsCommandPort should succeed");
    port.seek(1, 30).expect("seek via OsCommandPort should succeed");
    port.stop(1).expect("stop via OsCommandPort should succeed");
}

#[test]
fn immediate_ui_only_stop_presents_ui_only_strictly_before_stop_nonblocking() {
    let (mut runtime, log) = build_logging_runtime();

    let gen = runtime
        .player_mut()
        .load("https://example.invalid/video.mp4")
        .expect("load should succeed");
    assert!(runtime
        .player_mut()
        .on_stream_ready(gen, 77)
        .expect("on_stream_ready should succeed"));
    runtime
        .compositor_mut()
        .set_mode(CompositorMode::VideoWithOsd);
    runtime
        .compositor_mut()
        .set_video_token(Some(VideoInteropToken::new(77, 1)));
    log.lock().expect("log lock").clear();

    runtime
        .stop_playback(true)
        .expect("stop_playback(true) should succeed");

    assert_eq!(runtime.compositor().mode(), CompositorMode::UiOnly);
    assert_eq!(runtime.compositor().video_token(), None);

    let events = log.lock().expect("log lock").clone();
    let ui_present_idx = events
        .iter()
        .position(|e| {
            matches!(
                e,
                RuntimeCall::PresentFrame {
                    mode: CompositorMode::UiOnly,
                    has_interop: false
                }
            )
        })
        .expect("expected UiOnly present_frame with no video interop token");
    let stop_nb_idx = events
        .iter()
        .position(|e| matches!(e, RuntimeCall::PlayerStopNonblocking))
        .expect("expected player.stop_nonblocking()");

    assert!(
        ui_present_idx < stop_nb_idx,
        "HA-01 violated: present_frame(UiOnly, None) must occur strictly before stop_nonblocking(); events = {events:?}"
    );
}

#[test]
fn audio_route_loss_hot_switches_hdmi_to_jack_to_null_without_stopping_playback() {
    let (mut runtime, log) = build_logging_runtime();

    let gen = runtime
        .player_mut()
        .load("https://example.invalid/audio-stream.m3u8")
        .expect("load should succeed");
    assert!(runtime
        .player_mut()
        .on_stream_ready(gen, 12)
        .expect("on_stream_ready should succeed"));
    assert_eq!(
        runtime.audio().active_route().map(|r| r.kind),
        Some(AudioOutputKind::Hdmi)
    );
    log.lock().expect("log lock").clear();

    // HDMI -> Jack
    let jack_events = runtime
        .handle_audio_route_lost("hdmi unplugged")
        .expect("HDMI -> Jack hot-switch should succeed");
    assert!(jack_events.iter().any(|e| matches!(
        e,
        OsEvent::AudioRouteChanged {
            route,
            is_fallback: true
        } if route.kind == AudioOutputKind::Jack
    )));
    assert_eq!(
        runtime.audio().active_route().map(|r| r.kind),
        Some(AudioOutputKind::Jack)
    );
    assert_eq!(runtime.player().state(), PlaybackState::Playing { generation: gen });

    // Jack -> Null
    let null_events = runtime
        .handle_audio_route_lost("jack unplugged")
        .expect("Jack -> Null hot-switch should succeed");
    assert!(null_events.iter().any(|e| matches!(
        e,
        OsEvent::AudioRouteChanged {
            route,
            is_fallback: true
        } if route.kind == AudioOutputKind::Null
    )));
    assert_eq!(
        runtime.audio().active_route().map(|r| r.kind),
        Some(AudioOutputKind::Null)
    );
    assert_eq!(runtime.player().state(), PlaybackState::Playing { generation: gen });

    let calls = log.lock().expect("log lock").clone();
    assert!(calls.contains(&RuntimeCall::PlayerSetAudioDevice(
        "alsa/plughw:CARD=Headphones".to_string()
    )));
    assert!(calls.contains(&RuntimeCall::PlayerSetAudioDevice("null".to_string())));
    assert!(
        !calls.iter().any(|c| matches!(
            c,
            RuntimeCall::PlayerStop | RuntimeCall::PlayerStopNonblocking
        )),
        "audio route loss hot-switch must not stop playback; calls = {calls:?}"
    );
}

#[test]
fn stub_system_telemetry_returns_valid_snapshot_with_zero_subprocesses() {
    fn assert_telemetry_port<T: SystemTelemetryPort + Send + Sync>() {}
    assert_telemetry_port::<StubSystemTelemetry>();

    let telemetry = StubSystemTelemetry::default();
    let port: &dyn SystemTelemetryPort = &telemetry;
    let first = port.snapshot();
    let second = port.snapshot();

    assert!(first.mem_available_bytes > 0);
    assert!(first.cpu_temp_millic >= 0);
    assert_eq!(first.throttled_flags, 0);
    assert_eq!(first.mem_available_bytes, second.mem_available_bytes);
    assert_eq!(first.cpu_temp_millic, second.cpu_temp_millic);
    assert_eq!(first.throttled_flags, second.throttled_flags);

    let src = include_str!("../src/lib.rs");
    assert!(
        !src.contains("std::process::Command") && !src.contains("Command::new"),
        "os-runtime stub telemetry must not spawn subprocesses"
    );
}

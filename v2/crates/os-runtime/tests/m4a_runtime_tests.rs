//! Acceptance tests for `M4a` `os-runtime` core slice:
//! atomic `UiOnly` stop, audio route-loss hot-switch (`HDMI -> Jack -> Null`),
//! and `SystemTelemetryPort` stub (no `OsCommandPort`).
//!
//! Offline only. Zero `#[ignore]`, zero `.skip(`, zero `Instant`/`elapsed()`.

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
use os_runtime::{OsRuntime, StubSystemTelemetry, SystemTelemetryPort, TelemetrySnapshot};
use player_mpv::{MpvDriver, MpvError, MpvPlayer, PlaybackState};

#[derive(Clone, Debug, PartialEq, Eq)]
enum RuntimeOp {
    PresentFrame {
        epoch: u64,
        mode: CompositorMode,
        dirty_len: usize,
        has_interop: bool,
    },
    StopNonblocking,
    Stop,
    SetAudioDevice(String),
}

struct DisplayState {
    viewport: ViewportSpec,
    next_error: Option<SurfaceError>,
    ops: Arc<Mutex<Vec<RuntimeOp>>>,
}

#[derive(Clone)]
struct RecordingDisplay {
    state: Arc<Mutex<DisplayState>>,
}

impl RecordingDisplay {
    fn new(
        width: u32,
        height: u32,
        surface_epoch: u64,
        ops: Arc<Mutex<Vec<RuntimeOp>>>,
    ) -> Self {
        Self {
            state: Arc::new(Mutex::new(DisplayState {
                viewport: ViewportSpec {
                    width,
                    height,
                    surface_epoch,
                },
                next_error: None,
                ops,
            })),
        }
    }

    fn fail_next_present(&self, err: SurfaceError) {
        self.state.lock().expect("display state lock").next_error = Some(err);
    }
}

impl DisplayOutput for RecordingDisplay {
    fn viewport(&self) -> ViewportSpec {
        self.state.lock().expect("display state lock").viewport
    }

    fn present_frame(
        &self,
        epoch: u64,
        mode: CompositorMode,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        let mut state = self.state.lock().expect("display state lock");
        state.ops.lock().expect("ops lock").push(RuntimeOp::PresentFrame {
            epoch,
            mode,
            dirty_len: dirty_rects.len(),
            has_interop: interop.is_some(),
        });
        if let Some(err) = state.next_error.take() {
            return Err(err);
        }
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        let mut state = self.state.lock().expect("display state lock");
        state.viewport.surface_epoch = new_epoch;
        state.viewport
    }
}

struct RecordingMpvDriver {
    ops: Arc<Mutex<Vec<RuntimeOp>>>,
    stop_nonblocking_calls: usize,
    stop_calls: usize,
    audio_devices: Vec<String>,
}

impl RecordingMpvDriver {
    fn new(ops: Arc<Mutex<Vec<RuntimeOp>>>) -> Self {
        Self {
            ops,
            stop_nonblocking_calls: 0,
            stop_calls: 0,
            audio_devices: Vec::new(),
        }
    }
}

impl MpvDriver for RecordingMpvDriver {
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
        self.stop_calls += 1;
        self.ops.lock().expect("ops lock").push(RuntimeOp::Stop);
        Ok(())
    }

    fn release_video_handle(&mut self) -> Result<(), MpvError> {
        Ok(())
    }

    fn stop_nonblocking(&mut self) -> Result<(), MpvError> {
        self.stop_nonblocking_calls += 1;
        self.ops
            .lock()
            .expect("ops lock")
            .push(RuntimeOp::StopNonblocking);
        Ok(())
    }

    fn set_audio_device(&mut self, device: &str) -> Result<(), MpvError> {
        self.audio_devices.push(device.to_string());
        self.ops
            .lock()
            .expect("ops lock")
            .push(RuntimeOp::SetAudioDevice(device.to_string()));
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

type TestRuntime =
    OsRuntime<RecordingDisplay, RecordingMpvDriver, FakeCecInput, FakeEvdevInput, FakeWifiStatus>;

fn build_runtime() -> (TestRuntime, RecordingDisplay, Arc<Mutex<Vec<RuntimeOp>>>) {
    let ops = Arc::new(Mutex::new(Vec::new()));
    let display = RecordingDisplay::new(1920, 1080, 1, Arc::clone(&ops));
    let compositor = Compositor::new(display.clone());

    let mut audio = AudioRouter::new(vec![
        Box::new(FakeAudioOutput::new(AudioOutputKind::Hdmi, "hdmi0", true)),
        Box::new(FakeAudioOutput::new(AudioOutputKind::Jack, "jack0", true)),
        Box::new(NullAudioOutput::new()),
    ]);
    audio.select_best().expect("hdmi audio should open");

    let player = MpvPlayer::new(RecordingMpvDriver::new(Arc::clone(&ops)));
    let runtime = OsRuntime::new(
        compositor,
        audio,
        player,
        FakeCecInput::new(),
        FakeEvdevInput::new(),
        FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None }),
    );
    (runtime, display, ops)
}

#[test]
fn stop_playback_true_exits_to_ui_only_before_stop_nonblocking() {
    let (mut runtime, _display, ops) = build_runtime();

    let gen = runtime
        .player_mut()
        .load("https://example.invalid/live.m3u8")
        .expect("load should succeed");
    assert!(runtime
        .player_mut()
        .on_stream_ready(gen, 99)
        .expect("on_stream_ready should succeed"));
    runtime
        .compositor_mut()
        .set_mode(CompositorMode::VideoWithOsd);
    runtime
        .compositor_mut()
        .set_video_token(Some(VideoInteropToken::new(99, 1)));

    runtime
        .stop_playback(true)
        .expect("stop_playback(true) should succeed");

    let recorded = ops.lock().expect("ops lock").clone();
    assert_eq!(
        recorded,
        vec![
            RuntimeOp::PresentFrame {
                epoch: 1,
                mode: CompositorMode::UiOnly,
                dirty_len: 0,
                has_interop: false,
            },
            RuntimeOp::StopNonblocking,
        ]
    );
    assert_eq!(runtime.compositor().mode(), CompositorMode::UiOnly);
    assert_eq!(runtime.compositor().video_token(), None);
    assert_eq!(runtime.player().driver().stop_nonblocking_calls, 1);
    assert_eq!(runtime.player().driver().stop_calls, 0);
}

#[test]
fn stop_playback_true_propagates_present_error_without_calling_stop_nonblocking() {
    let (mut runtime, display, ops) = build_runtime();

    let gen = runtime
        .player_mut()
        .load("https://example.invalid/live.m3u8")
        .expect("load should succeed");
    assert!(runtime
        .player_mut()
        .on_stream_ready(gen, 55)
        .expect("on_stream_ready should succeed"));
    runtime
        .compositor_mut()
        .set_mode(CompositorMode::VideoWithOsd);
    runtime
        .compositor_mut()
        .set_video_token(Some(VideoInteropToken::new(55, 1)));

    display.fail_next_present(SurfaceError::ContextReset { new_epoch: 7 });

    let err = runtime
        .stop_playback(true)
        .expect_err("present_frame error must propagate from stop_playback(true)");
    let _ = err;

    assert_eq!(runtime.compositor().mode(), CompositorMode::UiOnly);
    assert_eq!(runtime.compositor().video_token(), None);
    assert_eq!(runtime.player().driver().stop_nonblocking_calls, 0);
    assert_eq!(runtime.player().driver().stop_calls, 0);

    let recorded = ops.lock().expect("ops lock").clone();
    assert_eq!(
        recorded,
        vec![RuntimeOp::PresentFrame {
            epoch: 1,
            mode: CompositorMode::UiOnly,
            dirty_len: 0,
            has_interop: false,
        }]
    );
}

#[test]
fn handle_audio_route_lost_hot_switches_hdmi_to_jack_to_null_without_stopping() {
    let (mut runtime, _display, _ops) = build_runtime();

    assert_eq!(
        runtime.audio().active_route().map(|r| r.kind),
        Some(AudioOutputKind::Hdmi)
    );

    let gen = runtime
        .player_mut()
        .load("https://example.invalid/movie.m3u8")
        .expect("load should succeed");
    assert!(runtime
        .player_mut()
        .on_stream_ready(gen, 42)
        .expect("on_stream_ready should succeed"));

    let events1 = runtime
        .handle_audio_route_lost("hdmi unplugged")
        .expect("HDMI -> Jack hot-switch should succeed");
    assert_eq!(
        events1,
        vec![
            OsEvent::AudioRouteLost {
                device_id: DeviceId("hdmi0".to_string()),
                reason: "hdmi unplugged".to_string(),
            },
            OsEvent::AudioRouteChanged {
                route: AudioRoute {
                    kind: AudioOutputKind::Jack,
                    device_id: DeviceId("jack0".to_string()),
                    label: "jack0".to_string(),
                },
                is_fallback: true,
            },
        ]
    );
    assert_eq!(
        runtime.audio().active_route().map(|r| r.kind),
        Some(AudioOutputKind::Jack)
    );
    assert_eq!(
        runtime.player().state(),
        PlaybackState::Playing { generation: gen }
    );

    let events2 = runtime
        .handle_audio_route_lost("jack unplugged")
        .expect("Jack -> Null hot-switch should succeed");
    assert_eq!(
        events2,
        vec![
            OsEvent::AudioRouteLost {
                device_id: DeviceId("jack0".to_string()),
                reason: "jack unplugged".to_string(),
            },
            OsEvent::AudioRouteChanged {
                route: AudioRoute {
                    kind: AudioOutputKind::Null,
                    device_id: DeviceId("null".to_string()),
                    label: "Null".to_string(),
                },
                is_fallback: true,
            },
        ]
    );
    assert_eq!(
        runtime.audio().active_route().map(|r| r.kind),
        Some(AudioOutputKind::Null)
    );
    assert_eq!(
        runtime.player().driver().audio_devices,
        vec!["jack0".to_string(), "null".to_string()]
    );
    assert_eq!(runtime.player().driver().stop_nonblocking_calls, 0);
    assert_eq!(runtime.player().driver().stop_calls, 0);
    assert_eq!(
        runtime.player().state(),
        PlaybackState::Playing { generation: gen }
    );

    // `select_best` clears monotonic `lost_indices` so HDMI can be selected again.
    runtime
        .audio_mut()
        .select_best()
        .expect("select_best should reset lost indices and pick HDMI");
    assert_eq!(
        runtime.audio().active_route().map(|r| r.kind),
        Some(AudioOutputKind::Hdmi)
    );
    let events3 = runtime
        .handle_audio_route_lost("hdmi unplugged again")
        .expect("HDMI -> Jack should succeed again after select_best");
    assert_eq!(
        events3[1],
        OsEvent::AudioRouteChanged {
            route: AudioRoute {
                kind: AudioOutputKind::Jack,
                device_id: DeviceId("jack0".to_string()),
                label: "jack0".to_string(),
            },
            is_fallback: true,
        }
    );
}

#[test]
fn stub_system_telemetry_implements_port_with_zero_subprocesses() {
    let stub = StubSystemTelemetry::default();
    let port: &dyn SystemTelemetryPort = &stub;

    let first: TelemetrySnapshot = port.snapshot();
    let second: TelemetrySnapshot = port.snapshot();

    assert_eq!(first, second);
    assert!(!format!("{first:?}").is_empty());
}

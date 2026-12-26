//! Acceptance tests for `os-runtime` Constructor Injection DI facade.
//!
//! Offline only. Zero `#[ignore]` markers.

use std::sync::{Arc, Mutex};

use audio::{AudioOutput, AudioRouter};
use compositor::{Compositor, CompositorMode};
use contracts::common::{DeviceId, KeyCode, RectU32};
use contracts::display::{SurfaceError, ViewportSpec};
use contracts::os::{AudioError, AudioOutputKind, AudioRoute};
use display::{DisplayOutput, VideoInteropToken};
use hal_cec::FakeCecInput;
use hal_input::FakeEvdevInput;
use hal_wifi::{FakeWifiStatus, NetworkStatus};
use os_runtime::OsRuntime;
use player_mpv::{DriverCommand, FakeMpvDriver, MpvPlayer, PlaybackState};

#[derive(Debug, Default)]
struct FakeDisplayState {
    presented: Vec<(u64, Vec<RectU32>, Option<VideoInteropToken>)>,
    viewport: ViewportSpec,
}

#[derive(Clone)]
struct FakeDisplayOutput {
    state: Arc<Mutex<FakeDisplayState>>,
}

impl FakeDisplayOutput {
    fn new(width: u32, height: u32, surface_epoch: u64) -> (Self, Arc<Mutex<FakeDisplayState>>) {
        let state = Arc::new(Mutex::new(FakeDisplayState {
            presented: Vec::new(),
            viewport: ViewportSpec {
                width,
                height,
                surface_epoch,
            },
        }));
        (
            Self {
                state: Arc::clone(&state),
            },
            state,
        )
    }
}

impl DisplayOutput for FakeDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        self.state.lock().unwrap().viewport
    }

    fn present_frame(
        &self,
        epoch: u64,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        self.state
            .lock()
            .unwrap()
            .presented
            .push((epoch, dirty_rects.to_vec(), interop.copied()));
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        let mut guard = self.state.lock().unwrap();
        guard.viewport.surface_epoch = new_epoch;
        guard.viewport
    }
}

#[derive(Debug, Default)]
struct FakeAudioState {
    opened: bool,
    volumes: Vec<u8>,
    mutes: Vec<bool>,
}

struct FakeAudioOutput {
    route: AudioRoute,
    available: bool,
    state: Arc<Mutex<FakeAudioState>>,
}

impl FakeAudioOutput {
    fn new(kind: AudioOutputKind, id: &str, available: bool) -> (Self, Arc<Mutex<FakeAudioState>>) {
        let state = Arc::new(Mutex::new(FakeAudioState::default()));
        (
            Self {
                route: AudioRoute {
                    kind,
                    device_id: DeviceId(id.to_string()),
                    label: id.to_string(),
                },
                available,
                state: Arc::clone(&state),
            },
            state,
        )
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
        self.state.lock().unwrap().opened = true;
        Ok(())
    }

    fn set_volume(&mut self, volume: u8) -> Result<(), AudioError> {
        self.state.lock().unwrap().volumes.push(volume);
        Ok(())
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), AudioError> {
        self.state.lock().unwrap().mutes.push(muted);
        Ok(())
    }
}

fn build_runtime(
    cec: FakeCecInput,
    input: FakeEvdevInput,
    wifi: FakeWifiStatus,
) -> (
    OsRuntime<FakeDisplayOutput, FakeMpvDriver, FakeCecInput, FakeEvdevInput, FakeWifiStatus>,
    Arc<Mutex<FakeDisplayState>>,
    Arc<Mutex<FakeAudioState>>,
) {
    let (display, display_state) = FakeDisplayOutput::new(1920, 1080, 1);
    let compositor = Compositor::new(display);

    let (audio_out, audio_state) = FakeAudioOutput::new(AudioOutputKind::Hdmi, "hdmi0", true);
    let mut audio = AudioRouter::new(vec![Box::new(audio_out)]);
    audio.select_best().expect("hdmi audio should open");

    let player = MpvPlayer::new(FakeMpvDriver::new());
    let runtime = OsRuntime::new(compositor, audio, player, cec, input, wifi);
    (runtime, display_state, audio_state)
}

#[test]
fn polls_unified_key_codes_from_cec_and_evdev() {
    let cec = FakeCecInput::with_raw_events([0x01, 0x00]); // Up, Select
    let input = FakeEvdevInput::with_raw_codes([108, 158]); // Down, Back
    let wifi = FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None });

    let (runtime, _display_state, _audio_state) = build_runtime(cec, input, wifi);

    let mut polled = Vec::new();
    while let Some(key) = runtime.poll_key() {
        polled.push(key);
    }

    assert_eq!(polled.len(), 4);
    assert!(polled.contains(&KeyCode::Up));
    assert!(polled.contains(&KeyCode::Select));
    assert!(polled.contains(&KeyCode::Down));
    assert!(polled.contains(&KeyCode::Back));
    assert_eq!(runtime.poll_key(), None);
}

#[test]
fn polls_evdev_keys_when_cec_is_unavailable() {
    let cec = FakeCecInput::unavailable("/dev/cec0 missing");
    let input = FakeEvdevInput::with_raw_codes([102, 164]); // Home, PlayPause
    let wifi = FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None });

    let (runtime, _display_state, _audio_state) = build_runtime(cec, input, wifi);

    assert_eq!(runtime.poll_key(), Some(KeyCode::Home));
    assert_eq!(runtime.poll_key(), Some(KeyCode::PlayPause));
    assert_eq!(runtime.poll_key(), None);
}

#[test]
fn presents_frames_via_compositor_with_mode_appropriate_video_token() {
    let (mut runtime, display_state, _audio_state) = build_runtime(
        FakeCecInput::new(),
        FakeEvdevInput::new(),
        FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None }),
    );

    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    }];
    let token = VideoInteropToken::new(42, 1);

    // UiOnly must never present a video interop token.
    runtime.compositor_mut().set_video_token(Some(token));
    runtime.present(&dirty).expect("ui present should succeed");

    // VideoWithOsd must forward the attached token.
    runtime
        .compositor_mut()
        .set_mode(CompositorMode::VideoWithOsd);
    runtime.present(&dirty).expect("video present should succeed");

    let presented = display_state.lock().unwrap().presented.clone();
    assert_eq!(presented.len(), 2);
    assert_eq!(presented[0].0, 1);
    assert_eq!(presented[0].2, None);
    assert_eq!(presented[1].0, 1);
    assert_eq!(presented[1].2, Some(token));
}

#[test]
fn routes_audio_volume_and_mute_to_active_output_and_player() {
    let (mut runtime, _display_state, audio_state) = build_runtime(
        FakeCecInput::new(),
        FakeEvdevInput::new(),
        FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None }),
    );

    runtime.set_volume(65).expect("set_volume should succeed");
    runtime.set_muted(true).expect("set_muted should succeed");

    assert_eq!(runtime.audio().volume(), 65);
    assert!(runtime.audio().is_muted());
    assert_eq!(runtime.player().volume(), 65);
    assert!(runtime.player().is_muted());

    let audio_guard = audio_state.lock().unwrap();
    assert!(audio_guard.opened);
    assert_eq!(audio_guard.volumes, vec![65]);
    assert_eq!(audio_guard.mutes, vec![true]);
    drop(audio_guard);

    let cmds = runtime.player().driver().commands();
    assert!(cmds.contains(&DriverCommand::SetVolume(65)));
    assert!(cmds.contains(&DriverCommand::SetMuted(true)));
}

#[test]
fn stop_clears_video_layer_and_releases_handle_ha01() {
    let (mut runtime, display_state, _audio_state) = build_runtime(
        FakeCecInput::new(),
        FakeEvdevInput::new(),
        FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None }),
    );

    let gen = runtime
        .player_mut()
        .load("https://example.invalid/stream.m3u8")
        .expect("load should succeed");
    assert!(runtime
        .player_mut()
        .on_stream_ready(gen, 99)
        .expect("on_stream_ready should succeed"));
    runtime
        .compositor_mut()
        .set_video_token(Some(VideoInteropToken::new(99, 1)));
    runtime
        .compositor_mut()
        .set_mode(CompositorMode::VideoOnly);

    runtime.stop().expect("stop should succeed");

    // Player is idle with handle released.
    assert_eq!(runtime.player().state(), PlaybackState::Idle);
    assert_eq!(runtime.player().video_handle(), None);
    assert!(runtime.player().driver().is_video_handle_released());
    assert!(runtime
        .player()
        .driver()
        .commands()
        .contains(&DriverCommand::Stop));
    assert!(runtime
        .player()
        .driver()
        .commands()
        .contains(&DriverCommand::ReleaseVideoHandle));

    // HA-01: Compositor is back in UiOnly with no video token.
    assert_eq!(runtime.compositor().mode(), CompositorMode::UiOnly);
    assert_eq!(runtime.compositor().video_token(), None);

    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    }];
    runtime.present(&dirty).expect("post-stop present succeeds");
    let presented = display_state.lock().unwrap().presented.clone();
    assert_eq!(presented.len(), 1);
    assert_eq!(presented[0].2, None);
}

#[test]
fn returns_network_status_from_injected_wifi_port() {
    let expected = NetworkStatus::Connected {
        interface: "wlan0".to_string(),
        ssid: Some("HomeNet".to_string()),
        signal_dbm: Some(-52),
    };
    let (runtime, _display_state, _audio_state) = build_runtime(
        FakeCecInput::new(),
        FakeEvdevInput::new(),
        FakeWifiStatus::new(expected.clone()),
    );

    assert_eq!(runtime.network_status(), expected);
}

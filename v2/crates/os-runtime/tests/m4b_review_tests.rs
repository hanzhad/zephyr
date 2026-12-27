//! Regression tests for PR #155 auto-review findings.
//!
//! Offline only. Zero `#[ignore]`, zero `.skip(`, zero `Instant`/`elapsed()`.

use std::sync::{Arc, Mutex};

use audio::{AudioRouter, NullAudioOutput};
use compositor::{Compositor, CompositorMode};
use contracts::common::RectU32;
use contracts::display::{SurfaceError, ViewportSpec};
use display::{DisplayOutput, VideoInteropToken};
use hal_cec::FakeCecInput;
use hal_input::FakeEvdevInput;
use hal_wifi::{FakeWifiStatus, NetworkStatus};
use kernel_ports::{OsCommandPort, PlaySpec};
use os_runtime::{OsRuntime, OsRuntimeError};
use player_mpv::{MpvDriver, MpvError, MpvPlayer, PlaybackState};

#[derive(Clone, Debug, PartialEq, Eq)]
enum DriverOp {
    LoadFile(String),
    SetPaused(bool),
    StopNonblocking,
}

struct FailOncePauseDriver {
    fail_next_pause: bool,
    ops: Arc<Mutex<Vec<DriverOp>>>,
}

impl FailOncePauseDriver {
    fn new(ops: Arc<Mutex<Vec<DriverOp>>>) -> Self {
        Self {
            fail_next_pause: true,
            ops,
        }
    }
}

impl MpvDriver for FailOncePauseDriver {
    fn load_file(&mut self, url: &str) -> Result<(), MpvError> {
        self.ops
            .lock()
            .expect("ops lock")
            .push(DriverOp::LoadFile(url.to_string()));
        Ok(())
    }

    fn set_paused(&mut self, paused: bool) -> Result<(), MpvError> {
        self.ops
            .lock()
            .expect("ops lock")
            .push(DriverOp::SetPaused(paused));
        if self.fail_next_pause {
            self.fail_next_pause = false;
            return Err(MpvError::Driver("simulated pause failure".to_string()));
        }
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
        Ok(())
    }

    fn stop_nonblocking(&mut self) -> Result<(), MpvError> {
        self.ops
            .lock()
            .expect("ops lock")
            .push(DriverOp::StopNonblocking);
        Ok(())
    }

    fn release_video_handle(&mut self) -> Result<(), MpvError> {
        Ok(())
    }

    fn set_audio_device(&mut self, _device: &str) -> Result<(), MpvError> {
        Ok(())
    }
}

struct StubDisplay;

impl DisplayOutput for StubDisplay {
    fn viewport(&self) -> ViewportSpec {
        ViewportSpec {
            width: 1280,
            height: 720,
            surface_epoch: 1,
        }
    }

    fn present_frame(
        &self,
        _epoch: u64,
        _mode: CompositorMode,
        _dirty_rects: &[RectU32],
        _interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        ViewportSpec {
            surface_epoch: new_epoch,
            ..self.viewport()
        }
    }
}

#[test]
fn drain_commands_preserves_remaining_commands_after_driver_error() {
    let ops = Arc::new(Mutex::new(Vec::new()));
    let mut runtime = OsRuntime::new(
        Compositor::new(StubDisplay),
        AudioRouter::new(vec![Box::new(NullAudioOutput::default())]),
        MpvPlayer::new(FailOncePauseDriver::new(Arc::clone(&ops))),
        FakeCecInput::new(),
        FakeEvdevInput::new(),
        FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None }),
    );

    OsCommandPort::play(
        &runtime,
        PlaySpec {
            gen: 1,
            url: "https://example.invalid/live.m3u8".to_string(),
            start_position_sec: None,
            headers: Vec::new(),
        },
    )
    .expect("play(1) should enqueue");
    OsCommandPort::pause(&runtime, 1).expect("pause(1) should enqueue");
    OsCommandPort::stop(&runtime, 1).expect("stop(1) should enqueue");

    let err = runtime
        .drain_commands()
        .expect_err("first drain must return pause error");
    assert_eq!(
        err,
        OsRuntimeError::Player(MpvError::Driver("simulated pause failure".to_string()))
    );

    let applied = runtime
        .drain_commands()
        .expect("second drain must execute queued stop(1)");
    assert_eq!(applied, 1);

    let recorded = ops.lock().expect("ops lock").clone();
    assert_eq!(
        recorded,
        vec![
            DriverOp::LoadFile("https://example.invalid/live.m3u8".to_string()),
            DriverOp::SetPaused(true),
            DriverOp::StopNonblocking,
        ]
    );
    assert_eq!(runtime.player().state(), PlaybackState::Idle);
    assert_eq!(runtime.compositor().mode(), CompositorMode::UiOnly);
}

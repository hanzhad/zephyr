//! Regression tests for PR #154 auto-review findings.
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
use os_runtime::{OsRuntime, OsRuntimeError};
use player_mpv::{MpvDriver, MpvError, MpvPlayer, PlaybackState};

#[derive(Default)]
struct CountingDriver {
    release_video_handle_calls: usize,
    stop_nonblocking_calls: usize,
}

impl MpvDriver for CountingDriver {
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
        Ok(())
    }

    fn stop_nonblocking(&mut self) -> Result<(), MpvError> {
        self.stop_nonblocking_calls += 1;
        Ok(())
    }

    fn release_video_handle(&mut self) -> Result<(), MpvError> {
        self.release_video_handle_calls += 1;
        Ok(())
    }

    fn set_audio_device(&mut self, _device: &str) -> Result<(), MpvError> {
        Ok(())
    }
}

struct ResettingDisplay {
    viewport: ViewportSpec,
    next_error: Arc<Mutex<Option<SurfaceError>>>,
}

impl DisplayOutput for ResettingDisplay {
    fn viewport(&self) -> ViewportSpec {
        self.viewport
    }

    fn present_frame(
        &self,
        _epoch: u64,
        _mode: CompositorMode,
        _dirty_rects: &[RectU32],
        _interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        if let Some(err) = self.next_error.lock().expect("lock").take() {
            return Err(err);
        }
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        ViewportSpec {
            surface_epoch: new_epoch,
            ..self.viewport
        }
    }
}

#[test]
fn stop_nonblocking_releases_video_handle_and_resets_state() {
    let mut player = MpvPlayer::new(CountingDriver::default());

    let gen = player
        .load("https://example.invalid/live.m3u8")
        .expect("load should succeed");
    assert!(player
        .on_stream_ready(gen, 42)
        .expect("on_stream_ready should succeed"));
    assert_eq!(player.video_handle(), Some(42));

    player
        .stop_nonblocking()
        .expect("stop_nonblocking should succeed");

    assert_eq!(player.driver().stop_nonblocking_calls, 1);
    assert_eq!(player.driver().release_video_handle_calls, 1);
    assert_eq!(player.video_handle(), None);
    assert_eq!(player.state(), PlaybackState::Idle);
}

#[test]
fn stop_playback_true_preserves_typed_surface_error() {
    let display = ResettingDisplay {
        viewport: ViewportSpec {
            width: 1280,
            height: 720,
            surface_epoch: 1,
        },
        next_error: Arc::new(Mutex::new(Some(SurfaceError::ContextReset {
            new_epoch: 7,
        }))),
    };
    let mut runtime = OsRuntime::new(
        Compositor::new(display),
        AudioRouter::new(vec![Box::new(NullAudioOutput::default())]),
        MpvPlayer::new(CountingDriver::default()),
        FakeCecInput::new(),
        FakeEvdevInput::new(),
        FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None }),
    );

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

    let err = runtime
        .stop_playback(true)
        .expect_err("stop_playback(true) must return SurfaceError");
    assert_eq!(
        err,
        OsRuntimeError::Surface(SurfaceError::ContextReset { new_epoch: 7 })
    );
    assert_eq!(runtime.player().driver().stop_nonblocking_calls, 0);
}

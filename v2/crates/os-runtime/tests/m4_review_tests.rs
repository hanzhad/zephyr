//! Deterministic regression tests for PR #153 auto-review findings:
//! 1. `stop_playback(true)` propagates `exit_to_ui_only` errors without calling
//!    `stop_nonblocking()`.
//! 2. `OsRuntime::drain_commands()` pops and applies queued `OsCommandPort`
//!    commands to the underlying player/compositor.
//! 3. `OsCommandPort` queue is bounded at `MAX_QUEUED_COMMANDS` and returns
//!    `Err(PortError::Full)` instead of growing unboundedly.

use std::sync::{Arc, Mutex};

use audio::{AudioRouter, NullAudioOutput};
use compositor::{Compositor, CompositorMode};
use contracts::common::RectU32;
use contracts::display::{SurfaceError, ViewportSpec};
use display::{DisplayOutput, VideoInteropToken};
use hal_cec::FakeCecInput;
use hal_input::FakeEvdevInput;
use hal_wifi::{FakeWifiStatus, NetworkStatus};
use kernel_ports::{OsCommandPort, PlaySpec, PortError};
use os_runtime::{OsRuntime, MAX_QUEUED_COMMANDS};
use player_mpv::{MpvDriver, MpvError, MpvPlayer};

#[derive(Debug, Clone, PartialEq, Eq)]
enum RecordedCall {
    PresentFrame {
        mode: CompositorMode,
        has_interop: bool,
    },
    LoadFile(String),
    SetPaused(bool),
    SeekMs(u64),
    StopNonblocking,
    Stop,
    ReleaseVideoHandle,
}

#[derive(Clone)]
struct ControlledDisplayOutput {
    viewport: ViewportSpec,
    fail_present: bool,
    calls: Arc<Mutex<Vec<RecordedCall>>>,
}

impl DisplayOutput for ControlledDisplayOutput {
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
        self.calls
            .lock()
            .expect("calls lock")
            .push(RecordedCall::PresentFrame {
                mode,
                has_interop: interop.is_some(),
            });
        if self.fail_present {
            Err(SurfaceError::DeviceLost)
        } else {
            Ok(())
        }
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        ViewportSpec {
            surface_epoch: new_epoch,
            ..self.viewport
        }
    }
}

#[derive(Clone)]
struct RecordingMpvDriver {
    calls: Arc<Mutex<Vec<RecordedCall>>>,
}

impl MpvDriver for RecordingMpvDriver {
    fn load_file(&mut self, url: &str) -> Result<(), MpvError> {
        self.calls
            .lock()
            .expect("calls lock")
            .push(RecordedCall::LoadFile(url.to_string()));
        Ok(())
    }

    fn set_paused(&mut self, paused: bool) -> Result<(), MpvError> {
        self.calls
            .lock()
            .expect("calls lock")
            .push(RecordedCall::SetPaused(paused));
        Ok(())
    }

    fn seek_ms(&mut self, position_ms: u64) -> Result<(), MpvError> {
        self.calls
            .lock()
            .expect("calls lock")
            .push(RecordedCall::SeekMs(position_ms));
        Ok(())
    }

    fn set_volume(&mut self, _volume: u8) -> Result<(), MpvError> {
        Ok(())
    }

    fn set_muted(&mut self, _muted: bool) -> Result<(), MpvError> {
        Ok(())
    }

    fn stop(&mut self) -> Result<(), MpvError> {
        self.calls
            .lock()
            .expect("calls lock")
            .push(RecordedCall::Stop);
        Ok(())
    }

    fn stop_nonblocking(&mut self) -> Result<(), MpvError> {
        self.calls
            .lock()
            .expect("calls lock")
            .push(RecordedCall::StopNonblocking);
        Ok(())
    }

    fn release_video_handle(&mut self) -> Result<(), MpvError> {
        self.calls
            .lock()
            .expect("calls lock")
            .push(RecordedCall::ReleaseVideoHandle);
        Ok(())
    }
}

type ReviewTestRuntime = OsRuntime<
    ControlledDisplayOutput,
    RecordingMpvDriver,
    FakeCecInput,
    FakeEvdevInput,
    FakeWifiStatus,
>;

fn build_runtime(fail_present: bool) -> (ReviewTestRuntime, Arc<Mutex<Vec<RecordedCall>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let display = ControlledDisplayOutput {
        viewport: ViewportSpec {
            width: 1920,
            height: 1080,
            surface_epoch: 1,
        },
        fail_present,
        calls: Arc::clone(&calls),
    };
    let compositor = Compositor::new(display);
    let mut audio = AudioRouter::new(vec![Box::new(NullAudioOutput::new())]);
    audio.select_best().expect("null route should be selected");
    let player = MpvPlayer::new(RecordingMpvDriver {
        calls: Arc::clone(&calls),
    });
    let runtime = OsRuntime::new(
        compositor,
        audio,
        player,
        FakeCecInput::new(),
        FakeEvdevInput::new(),
        FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None }),
    );
    (runtime, calls)
}

#[test]
fn stop_playback_propagates_present_frame_error_without_stopping_driver() {
    let (mut runtime, calls) = build_runtime(true);

    let err = runtime
        .stop_playback(true)
        .expect_err("present_frame error must be propagated");
    assert!(matches!(err, MpvError::Driver(_)), "unexpected error: {err:?}");

    let recorded = calls.lock().expect("calls lock").clone();
    assert!(
        recorded.contains(&RecordedCall::PresentFrame {
            mode: CompositorMode::UiOnly,
            has_interop: false,
        }),
        "expected UiOnly present_frame attempt; calls = {recorded:?}"
    );
    assert!(
        !recorded.contains(&RecordedCall::StopNonblocking),
        "stop_nonblocking must not be called when exit_to_ui_only fails; calls = {recorded:?}"
    );
    assert!(
        !recorded.contains(&RecordedCall::Stop),
        "stop must not be called when exit_to_ui_only fails; calls = {recorded:?}"
    );
}

#[test]
fn drain_commands_applies_queued_play_and_stop_to_driver() {
    let (mut runtime, calls) = build_runtime(false);
    let url = "https://example.invalid/review-stream.m3u8".to_string();

    runtime
        .play(PlaySpec {
            gen: 7,
            url: url.clone(),
            start_position_sec: None,
            headers: Vec::new(),
        })
        .expect("play should enqueue");
    assert_eq!(runtime.drain_commands().expect("drain play"), 1);

    runtime.stop(7).expect("stop should enqueue");
    assert_eq!(runtime.drain_commands().expect("drain stop"), 1);
    assert_eq!(runtime.drain_commands().expect("drain empty"), 0);

    let recorded = calls.lock().expect("calls lock").clone();
    let load_idx = recorded
        .iter()
        .position(|c| matches!(c, RecordedCall::LoadFile(u) if u == &url))
        .expect("expected LoadFile(url) call");
    let stop_idx = recorded
        .iter()
        .position(|c| matches!(c, RecordedCall::StopNonblocking))
        .expect("expected StopNonblocking call");
    assert!(load_idx < stop_idx, "expected play before stop; calls = {recorded:?}");
}

#[test]
fn command_queue_rejects_enqueue_past_max_queued_commands() {
    let (mut runtime, _calls) = build_runtime(false);

    for i in 0..MAX_QUEUED_COMMANDS {
        let gen = (i as u64) + 1;
        runtime
            .play(PlaySpec {
                gen,
                url: format!("https://example.invalid/stream-{gen}.m3u8"),
                start_position_sec: None,
                headers: Vec::new(),
            })
            .expect("enqueue within capacity should succeed");
    }

    let overflow_gen = (MAX_QUEUED_COMMANDS as u64) + 1;
    let err = runtime
        .play(PlaySpec {
            gen: overflow_gen,
            url: "https://example.invalid/overflow.m3u8".to_string(),
            start_position_sec: None,
            headers: Vec::new(),
        })
        .expect_err("enqueue past MAX_QUEUED_COMMANDS must fail");
    assert_eq!(err, PortError::Full);

    let drained = runtime.drain_commands().expect("drain full queue");
    assert_eq!(drained, MAX_QUEUED_COMMANDS);

    // Confirm active_gen was not corrupted by the rejected overflow play.
    assert!(runtime.stop(overflow_gen).is_err());
    runtime
        .stop(MAX_QUEUED_COMMANDS as u64)
        .expect("previous active_gen should remain intact after rejected overflow");
    assert_eq!(runtime.drain_commands().expect("drain stop"), 1);
}

#[test]
fn play_with_start_position_sec_applies_seek_on_drain() {
    let (mut runtime, calls) = build_runtime(false);
    let url = "https://example.invalid/resume-stream.m3u8".to_string();

    runtime
        .play(PlaySpec {
            gen: 1,
            url: url.clone(),
            start_position_sec: Some(30),
            headers: Vec::new(),
        })
        .expect("play with start_position_sec should enqueue");
    assert_eq!(runtime.drain_commands().expect("drain play"), 1);

    let recorded = calls.lock().expect("calls lock").clone();
    let load_idx = recorded
        .iter()
        .position(|c| matches!(c, RecordedCall::LoadFile(u) if u == &url))
        .expect("expected LoadFile call");
    let seek_idx = recorded
        .iter()
        .position(|c| matches!(c, RecordedCall::SeekMs(30_000)))
        .expect("expected SeekMs(30_000) call");
    assert!(
        load_idx < seek_idx,
        "expected LoadFile before SeekMs; calls = {recorded:?}"
    );
}

#[test]
fn play_with_non_empty_headers_is_rejected_at_enqueue() {
    let (mut runtime, calls) = build_runtime(false);

    let err = runtime
        .play(PlaySpec {
            gen: 2,
            url: "https://example.invalid/authed.m3u8".to_string(),
            start_position_sec: None,
            headers: vec![("Authorization".to_string(), "Bearer secret".to_string())],
        })
        .expect_err("custom headers must be rejected when unsupported by mpv driver");
    assert!(
        matches!(err, PortError::Rejected { .. }),
        "unexpected error: {err:?}"
    );

    assert_eq!(runtime.drain_commands().expect("drain empty queue"), 0);
    assert!(calls.lock().expect("calls lock").is_empty());
}

#[test]
fn stale_commands_are_dropped_at_drain_without_calling_driver() {
    let (mut runtime, calls) = build_runtime(false);

    // Gen 10: pause and seek queued, then superseded by play(11) before drain.
    runtime
        .play(PlaySpec {
            gen: 10,
            url: "https://example.invalid/s10.m3u8".to_string(),
            start_position_sec: None,
            headers: Vec::new(),
        })
        .expect("play 10");
    assert_eq!(runtime.drain_commands().expect("drain play 10"), 1);
    runtime
        .player_mut()
        .on_stream_ready(10, 100)
        .expect("ready 10");

    runtime.pause(10).expect("pause 10");
    runtime.seek(10, 45).expect("seek 10");
    runtime
        .play(PlaySpec {
            gen: 11,
            url: "https://example.invalid/s11.m3u8".to_string(),
            start_position_sec: None,
            headers: Vec::new(),
        })
        .expect("play 11");

    calls.lock().expect("calls lock").clear();
    let applied = runtime
        .drain_commands()
        .expect("drain superseded pause/seek");
    assert_eq!(applied, 1, "only play 11 should apply");

    let recorded = calls.lock().expect("calls lock").clone();
    assert!(
        !recorded
            .iter()
            .any(|c| matches!(c, RecordedCall::SetPaused(_))),
        "stale pause called driver: {recorded:?}"
    );
    assert!(
        !recorded
            .iter()
            .any(|c| matches!(c, RecordedCall::SeekMs(_))),
        "stale seek called driver: {recorded:?}"
    );
    assert!(recorded
        .iter()
        .any(|c| matches!(c, RecordedCall::LoadFile(u) if u.ends_with("s11.m3u8"))));

    // Gen 11: resume queued, then superseded by play(12) before drain.
    runtime
        .player_mut()
        .on_stream_ready(11, 101)
        .expect("ready 11");
    runtime.player_mut().pause().expect("pause player 11");
    runtime.resume(11).expect("resume 11");
    runtime
        .play(PlaySpec {
            gen: 12,
            url: "https://example.invalid/s12.m3u8".to_string(),
            start_position_sec: None,
            headers: Vec::new(),
        })
        .expect("play 12");

    calls.lock().expect("calls lock").clear();
    let applied = runtime.drain_commands().expect("drain superseded resume");
    assert_eq!(applied, 1, "only play 12 should apply");

    let recorded = calls.lock().expect("calls lock").clone();
    assert!(
        !recorded
            .iter()
            .any(|c| matches!(c, RecordedCall::SetPaused(false))),
        "stale resume called driver: {recorded:?}"
    );
    assert!(recorded
        .iter()
        .any(|c| matches!(c, RecordedCall::LoadFile(u) if u.ends_with("s12.m3u8"))));

    // Gen 12: stop queued, then superseded by play(13) before drain.
    runtime.stop(12).expect("stop 12");
    runtime
        .play(PlaySpec {
            gen: 13,
            url: "https://example.invalid/s13.m3u8".to_string(),
            start_position_sec: None,
            headers: Vec::new(),
        })
        .expect("play 13");

    calls.lock().expect("calls lock").clear();
    let applied = runtime.drain_commands().expect("drain superseded stop");
    assert_eq!(applied, 1, "only play 13 should apply");

    let recorded = calls.lock().expect("calls lock").clone();
    assert!(
        !recorded
            .iter()
            .any(|c| matches!(c, RecordedCall::StopNonblocking | RecordedCall::Stop)),
        "stale stop called driver: {recorded:?}"
    );
    assert!(recorded
        .iter()
        .any(|c| matches!(c, RecordedCall::LoadFile(u) if u.ends_with("s13.m3u8"))));
}

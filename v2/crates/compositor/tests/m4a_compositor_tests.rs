//! Acceptance tests for `M4a` compositor atomic `UiOnly` exit.
//!
//! Offline only. Zero `#[ignore]`, zero `.skip(`, zero `Instant`/`elapsed()`.

use std::sync::{Arc, Mutex};

use compositor::{Compositor, CompositorMode};
use contracts::common::RectU32;
use contracts::display::{SurfaceError, ViewportSpec};
use display::{DisplayOutput, VideoInteropToken};

#[derive(Clone, Debug, PartialEq, Eq)]
struct PresentedCall {
    epoch: u64,
    mode: CompositorMode,
    dirty_rects: Vec<RectU32>,
    interop: Option<VideoInteropToken>,
}

#[derive(Default)]
struct RecordingState {
    viewport: ViewportSpec,
    calls: Vec<PresentedCall>,
    next_error: Option<SurfaceError>,
}

#[derive(Clone)]
struct RecordingDisplay {
    state: Arc<Mutex<RecordingState>>,
}

impl RecordingDisplay {
    fn new(width: u32, height: u32, surface_epoch: u64) -> Self {
        Self {
            state: Arc::new(Mutex::new(RecordingState {
                viewport: ViewportSpec {
                    width,
                    height,
                    surface_epoch,
                },
                calls: Vec::new(),
                next_error: None,
            })),
        }
    }

    fn calls(&self) -> Vec<PresentedCall> {
        self.state.lock().expect("recording state lock").calls.clone()
    }

    fn fail_next_present(&self, err: SurfaceError) {
        self.state.lock().expect("recording state lock").next_error = Some(err);
    }
}

impl DisplayOutput for RecordingDisplay {
    fn viewport(&self) -> ViewportSpec {
        self.state.lock().expect("recording state lock").viewport
    }

    fn present_frame(
        &self,
        epoch: u64,
        mode: CompositorMode,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        let mut state = self.state.lock().expect("recording state lock");
        state.calls.push(PresentedCall {
            epoch,
            mode,
            dirty_rects: dirty_rects.to_vec(),
            interop: interop.copied(),
        });
        if let Some(err) = state.next_error.take() {
            return Err(err);
        }
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        let mut state = self.state.lock().expect("recording state lock");
        state.viewport.surface_epoch = new_epoch;
        state.viewport
    }
}

#[test]
fn exit_to_ui_only_sets_mode_clears_token_and_presents_ui_only_frame() {
    let display = RecordingDisplay::new(1920, 1080, 4);
    let mut compositor = Compositor::new(display.clone());
    let token = VideoInteropToken::new(0xCAFE_BABE, 4);
    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    }];

    compositor.set_mode(CompositorMode::VideoWithOsd);
    compositor.set_video_token(Some(token));
    assert_eq!(compositor.mode(), CompositorMode::VideoWithOsd);
    assert_eq!(compositor.video_token(), Some(token));

    compositor
        .exit_to_ui_only(&dirty)
        .expect("exit_to_ui_only should succeed");

    assert_eq!(compositor.mode(), CompositorMode::UiOnly);
    assert_eq!(compositor.video_token(), None);

    let calls = display.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].epoch, 4);
    assert_eq!(calls[0].mode, CompositorMode::UiOnly);
    assert_eq!(calls[0].dirty_rects, dirty);
    assert_eq!(calls[0].interop, None);
}

#[test]
fn exit_to_ui_only_accepts_empty_dirty_rects() {
    let display = RecordingDisplay::new(1280, 720, 2);
    let mut compositor = Compositor::new(display.clone());

    compositor.set_mode(CompositorMode::VideoOnly);
    compositor.set_video_token(Some(VideoInteropToken::new(12, 2)));

    compositor
        .exit_to_ui_only(&[])
        .expect("exit_to_ui_only with empty dirty rects should succeed");

    assert_eq!(compositor.mode(), CompositorMode::UiOnly);
    assert_eq!(compositor.video_token(), None);

    let calls = display.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].epoch, 2);
    assert_eq!(calls[0].mode, CompositorMode::UiOnly);
    assert!(calls[0].dirty_rects.is_empty());
    assert_eq!(calls[0].interop, None);
}

#[test]
fn exit_to_ui_only_propagates_surface_error_after_switching_mode() {
    let display = RecordingDisplay::new(1920, 1080, 1);
    display.fail_next_present(SurfaceError::ContextReset { new_epoch: 9 });
    let mut compositor = Compositor::new(display.clone());

    compositor.set_mode(CompositorMode::VideoWithOsd);
    compositor.set_video_token(Some(VideoInteropToken::new(77, 1)));

    let err = compositor
        .exit_to_ui_only(&[])
        .expect_err("present_frame error must propagate");

    assert_eq!(err, SurfaceError::ContextReset { new_epoch: 9 });
    assert_eq!(compositor.mode(), CompositorMode::UiOnly);
    assert_eq!(compositor.video_token(), None);

    let calls = display.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].mode, CompositorMode::UiOnly);
    assert_eq!(calls[0].interop, None);
}

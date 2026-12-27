//! [test-writer] Executable tests for M4 `compositor` atomic HA-01 `UiOnly` exit.
//!
//! Expected public contract added to `compositor::Compositor<D>`:
//! - `pub fn exit_to_ui_only(&mut self, dirty_rects: &[RectU32]) -> Result<(), SurfaceError>`
//!   Sets mode to `CompositorMode::UiOnly`, clears any attached video interop token,
//!   and immediately calls `DisplayOutput::present_frame(epoch, CompositorMode::UiOnly, dirty_rects, None)`.
//!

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

#[derive(Clone)]
struct RecordingDisplayOutput {
    viewport: ViewportSpec,
    calls: Arc<Mutex<Vec<PresentedCall>>>,
}

impl RecordingDisplayOutput {
    fn new(width: u32, height: u32, surface_epoch: u64) -> Self {
        Self {
            viewport: ViewportSpec {
                width,
                height,
                surface_epoch,
            },
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn calls(&self) -> Vec<PresentedCall> {
        self.calls.lock().expect("calls lock").clone()
    }
}

impl DisplayOutput for RecordingDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        self.viewport
    }

    fn present_frame(
        &self,
        epoch: u64,
        mode: CompositorMode,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        self.calls.lock().expect("calls lock").push(PresentedCall {
            epoch,
            mode,
            dirty_rects: dirty_rects.to_vec(),
            interop: interop.copied(),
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

#[test]
fn exit_to_ui_only_clears_token_and_presents_ui_only_mode_ha01() {
    let output = RecordingDisplayOutput::new(1920, 1080, 3);
    let mut compositor = Compositor::new(output.clone());
    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    }];
    let token = VideoInteropToken::new(0xCAFE_BABE, 3);

    compositor.set_mode(CompositorMode::VideoWithOsd);
    compositor.set_video_token(Some(token));
    compositor
        .present(&dirty)
        .expect("video with osd present should succeed");

    compositor
        .exit_to_ui_only(&dirty)
        .expect("exit_to_ui_only should succeed");

    assert_eq!(compositor.mode(), CompositorMode::UiOnly);
    assert_eq!(compositor.video_token(), None);

    let calls = output.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].mode, CompositorMode::VideoWithOsd);
    assert_eq!(calls[0].interop, Some(token));
    assert_eq!(calls[1].epoch, 3);
    assert_eq!(calls[1].mode, CompositorMode::UiOnly);
    assert_eq!(calls[1].dirty_rects, dirty);
    assert_eq!(calls[1].interop, None);
}

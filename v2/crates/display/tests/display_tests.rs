use display::CompositorMode;
use std::sync::{Arc, Mutex};

use contracts::common::RectU32;
use contracts::display::{SurfaceError, ViewportSpec};
use display::{
    check_surface_epoch, rect_clamp_to_viewport, rect_union, DisplayOutput, VideoInteropToken,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct PresentedFrame {
    epoch: u64,
    dirty_rects: Vec<RectU32>,
    interop: Option<VideoInteropToken>,
}

struct MockDisplayOutput {
    viewport: Mutex<ViewportSpec>,
    presented: Mutex<Vec<PresentedFrame>>,
}

impl MockDisplayOutput {
    fn new(width: u32, height: u32, surface_epoch: u64) -> Self {
        Self {
            viewport: Mutex::new(ViewportSpec {
                width,
                height,
                surface_epoch,
            }),
            presented: Mutex::new(Vec::new()),
        }
    }

    fn presented_frames(&self) -> Vec<PresentedFrame> {
        self.presented.lock().expect("presented lock").clone()
    }
}

impl DisplayOutput for MockDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        *self.viewport.lock().expect("viewport lock")
    }

    fn present_frame(
        &self,
        epoch: u64,
        _mode: CompositorMode,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        let current_epoch = self.viewport.lock().expect("viewport lock").surface_epoch;
        check_surface_epoch(current_epoch, epoch)?;
        if let Some(token) = interop {
            if !token.is_valid_for_epoch(current_epoch) {
                return Err(SurfaceError::ContextReset {
                    new_epoch: current_epoch,
                });
            }
        }
        self.presented.lock().expect("presented lock").push(PresentedFrame {
            epoch,
            dirty_rects: dirty_rects.to_vec(),
            interop: interop.cloned(),
        });
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        let mut vp = self.viewport.lock().expect("viewport lock");
        vp.surface_epoch = new_epoch;
        *vp
    }
}

#[test]
fn display_output_presents_frame_and_reports_viewport() {
    let mock = Arc::new(MockDisplayOutput::new(1920, 1080, 1));
    let output: Arc<dyn DisplayOutput> = mock.clone();

    let vp = output.viewport();
    assert_eq!(
        vp,
        ViewportSpec {
            width: 1920,
            height: 1080,
            surface_epoch: 1,
        }
    );

    let dirty = [RectU32 {
        x: 16,
        y: 32,
        width: 320,
        height: 180,
    }];
    assert_eq!(output.present_frame(1, CompositorMode::UiOnly, &dirty, None), Ok(()));

    let frames = mock.presented_frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].epoch, 1);
    assert_eq!(frames[0].dirty_rects, dirty);
    assert_eq!(frames[0].interop, None);
}

#[test]
fn display_output_propagates_context_reset_on_stale_epoch() {
    let output = MockDisplayOutput::new(1280, 720, 1);
    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 1280,
        height: 720,
    }];

    let reset_vp = output.handle_context_reset(2);
    assert_eq!(reset_vp.surface_epoch, 2);
    assert_eq!(output.viewport().surface_epoch, 2);

    let err = output.present_frame(1, CompositorMode::UiOnly, &dirty, None)
        .expect_err("stale epoch must fail with ContextReset");
    assert_eq!(err, SurfaceError::ContextReset { new_epoch: 2 });
    assert!(mock_is_empty(&output));

    assert_eq!(output.present_frame(2, CompositorMode::UiOnly, &dirty, None), Ok(()));
    assert_eq!(output.presented_frames().len(), 1);
}

fn mock_is_empty(output: &MockDisplayOutput) -> bool {
    output.presented_frames().is_empty()
}

#[test]
fn display_output_propagates_context_reset_on_stale_interop_token() {
    let output = MockDisplayOutput::new(1920, 1080, 1);
    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 640,
        height: 360,
    }];

    let stale_token = VideoInteropToken::new(0xDEAD_BEEF, 1);
    assert_eq!(output.present_frame(1, CompositorMode::UiOnly, &dirty, Some(&stale_token)), Ok(()));

    let reset_vp = output.handle_context_reset(3);
    assert_eq!(reset_vp.surface_epoch, 3);

    let err = output.present_frame(3, CompositorMode::UiOnly, &dirty, Some(&stale_token))
        .expect_err("stale interop token must fail with ContextReset");
    assert_eq!(err, SurfaceError::ContextReset { new_epoch: 3 });

    let fresh_token = VideoInteropToken::new(0xCAFE_BABE, 3);
    assert_eq!(output.present_frame(3, CompositorMode::UiOnly, &dirty, Some(&fresh_token)), Ok(()));

    let frames = output.presented_frames();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[1].interop, Some(fresh_token));
}

#[test]
fn video_interop_token_validates_surface_epoch_and_equality() {
    let token = VideoInteropToken::new(42, 7);
    assert_eq!(token.handle(), 42);
    assert_eq!(token.surface_epoch(), 7);
    assert!(token.is_valid_for_epoch(7));
    assert!(!token.is_valid_for_epoch(6));
    assert!(!token.is_valid_for_epoch(8));

    let cloned = token.clone();
    assert_eq!(token, cloned);
    assert_ne!(token, VideoInteropToken::new(42, 8));
    assert_ne!(token, VideoInteropToken::new(43, 7));
    assert!(!format!("{token:?}").is_empty());
}

#[test]
fn rect_union_combines_overlapping_disjoint_and_empty_rects() {
    let a = RectU32 {
        x: 10,
        y: 20,
        width: 100,
        height: 50,
    };
    let b = RectU32 {
        x: 60,
        y: 40,
        width: 100,
        height: 80,
    };
    assert_eq!(
        rect_union(a, b),
        RectU32 {
            x: 10,
            y: 20,
            width: 150,
            height: 100,
        }
    );

    let left = RectU32 {
        x: 0,
        y: 0,
        width: 50,
        height: 50,
    };
    let right = RectU32 {
        x: 100,
        y: 80,
        width: 20,
        height: 30,
    };
    assert_eq!(
        rect_union(left, right),
        RectU32 {
            x: 0,
            y: 0,
            width: 120,
            height: 110,
        }
    );

    let empty = RectU32 {
        x: 500,
        y: 500,
        width: 0,
        height: 0,
    };
    assert_eq!(rect_union(a, empty), a);
    assert_eq!(rect_union(empty, a), a);

    let both_empty = rect_union(empty, RectU32 { x: 0, y: 0, width: 0, height: 10 });
    assert!(both_empty.width == 0 || both_empty.height == 0);
}

#[test]
fn rect_clamp_to_viewport_clips_and_handles_out_of_bounds() {
    let viewport = RectU32 {
        x: 100,
        y: 50,
        width: 800,
        height: 600,
    };

    // Completely inside
    let inside = RectU32 {
        x: 200,
        y: 100,
        width: 120,
        height: 80,
    };
    assert_eq!(rect_clamp_to_viewport(inside, viewport), inside);

    // Overlaps right and bottom edges
    let overflow_rb = RectU32 {
        x: 750,
        y: 500,
        width: 300,
        height: 300,
    };
    assert_eq!(
        rect_clamp_to_viewport(overflow_rb, viewport),
        RectU32 {
            x: 750,
            y: 500,
            width: 150,
            height: 150,
        }
    );

    // Overlaps left and top edges
    let overflow_lt = RectU32 {
        x: 40,
        y: 10,
        width: 200,
        height: 120,
    };
    assert_eq!(
        rect_clamp_to_viewport(overflow_lt, viewport),
        RectU32 {
            x: 100,
            y: 50,
            width: 140,
            height: 80,
        }
    );

    // Completely outside
    let outside = RectU32 {
        x: 1000,
        y: 700,
        width: 100,
        height: 100,
    };
    let clamped_outside = rect_clamp_to_viewport(outside, viewport);
    assert_eq!(clamped_outside.width, 0);
    assert_eq!(clamped_outside.height, 0);

    // Near u32::MAX must saturate without panicking
    let huge = RectU32 {
        x: u32::MAX - 10,
        y: u32::MAX - 10,
        width: 100,
        height: 100,
    };
    let clamped_huge = rect_clamp_to_viewport(huge, viewport);
    assert_eq!(clamped_huge.width, 0);
    assert_eq!(clamped_huge.height, 0);
}

#[test]
fn check_surface_epoch_matches_or_returns_context_reset() {
    assert_eq!(check_surface_epoch(5, 5), Ok(()));
    assert_eq!(
        check_surface_epoch(5, 4),
        Err(SurfaceError::ContextReset { new_epoch: 5 })
    );
    assert_eq!(
        check_surface_epoch(5, 6),
        Err(SurfaceError::ContextReset { new_epoch: 5 })
    );
}

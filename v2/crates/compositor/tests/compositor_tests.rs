use std::sync::{Arc, Mutex};

use compositor::{Compositor, CompositorMode};
use contracts::common::RectU32;
use contracts::display::{SurfaceError, ViewportSpec};
use display::{check_surface_epoch, DisplayOutput, VideoInteropToken};

#[derive(Clone, Debug, PartialEq, Eq)]
struct RecordedFrame {
    epoch: u64,
    dirty_rects: Vec<RectU32>,
    interop: Option<VideoInteropToken>,
}

#[derive(Clone)]
struct FakeDisplayOutput {
    state: Arc<Mutex<FakeState>>,
}

struct FakeState {
    viewport: ViewportSpec,
    frames: Vec<RecordedFrame>,
    next_error: Option<SurfaceError>,
}

impl FakeDisplayOutput {
    fn new(width: u32, height: u32, surface_epoch: u64) -> Self {
        Self {
            state: Arc::new(Mutex::new(FakeState {
                viewport: ViewportSpec {
                    width,
                    height,
                    surface_epoch,
                },
                frames: Vec::new(),
                next_error: None,
            })),
        }
    }

    fn frames(&self) -> Vec<RecordedFrame> {
        self.state.lock().expect("fake state lock").frames.clone()
    }

    fn fail_next_present(&self, err: SurfaceError) {
        self.state.lock().expect("fake state lock").next_error = Some(err);
    }
}

impl DisplayOutput for FakeDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        self.state.lock().expect("fake state lock").viewport
    }

    fn present_frame(
        &self,
        epoch: u64,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        let mut state = self.state.lock().expect("fake state lock");
        if let Some(err) = state.next_error.take() {
            return Err(err);
        }
        let current_epoch = state.viewport.surface_epoch;
        check_surface_epoch(current_epoch, epoch)?;
        if let Some(token) = interop {
            if !token.is_valid_for_epoch(current_epoch) {
                return Err(SurfaceError::ContextReset {
                    new_epoch: current_epoch,
                });
            }
        }
        state.frames.push(RecordedFrame {
            epoch,
            dirty_rects: dirty_rects.to_vec(),
            interop: interop.copied(),
        });
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        let mut state = self.state.lock().expect("fake state lock");
        state.viewport.surface_epoch = new_epoch;
        state.viewport
    }
}

fn full_hd_rect() -> RectU32 {
    RectU32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    }
}

#[test]
fn starts_in_ui_only_with_no_video_token() {
    let fake = FakeDisplayOutput::new(1920, 1080, 1);
    let mut compositor = Compositor::new(fake.clone());

    assert_eq!(compositor.mode(), CompositorMode::UiOnly);
    assert_eq!(compositor.video_token(), None);
    assert_eq!(compositor.surface_epoch(), 1);

    let dirty = [full_hd_rect()];
    assert_eq!(compositor.present(&dirty), Ok(()));

    let frames = fake.frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].epoch, 1);
    assert_eq!(frames[0].dirty_rects, dirty);
    assert_eq!(frames[0].interop, None);
}

#[test]
fn transitions_full_cycle_and_clears_video_token_on_ui_only() {
    let fake = FakeDisplayOutput::new(1920, 1080, 1);
    let mut compositor = Compositor::new(fake.clone());
    let dirty = [full_hd_rect()];
    let token = VideoInteropToken::new(0xABCD_1234, 1);

    // UiOnly -> VideoOnly
    compositor.set_mode(CompositorMode::VideoOnly);
    compositor.set_video_token(Some(token));
    assert_eq!(compositor.mode(), CompositorMode::VideoOnly);
    assert_eq!(compositor.video_token(), Some(token));
    assert_eq!(compositor.present(&dirty), Ok(()));

    // VideoOnly -> VideoWithOsd
    compositor.set_mode(CompositorMode::VideoWithOsd);
    assert_eq!(compositor.mode(), CompositorMode::VideoWithOsd);
    assert_eq!(compositor.video_token(), Some(token));
    assert_eq!(compositor.present(&dirty), Ok(()));

    // VideoWithOsd -> UiOnly (HA-01: clean exit clears video surface/token)
    compositor.set_mode(CompositorMode::UiOnly);
    assert_eq!(compositor.mode(), CompositorMode::UiOnly);
    assert_eq!(compositor.video_token(), None);
    assert_eq!(compositor.present(&dirty), Ok(()));

    let frames = fake.frames();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].interop, Some(token));
    assert_eq!(frames[1].interop, Some(token));
    assert_eq!(frames[2].interop, None);
}

#[test]
fn ui_only_never_presents_video_token() {
    let fake = FakeDisplayOutput::new(1280, 720, 1);
    let mut compositor = Compositor::new(fake.clone());
    let dirty = [RectU32 {
        x: 0,
        y: 0,
        width: 1280,
        height: 720,
    }];
    let token = VideoInteropToken::new(0xDEAD_BEEF, 1);

    compositor.set_video_token(Some(token));
    assert_eq!(compositor.mode(), CompositorMode::UiOnly);
    assert_eq!(compositor.present(&dirty), Ok(()));

    let frames = fake.frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].interop, None);
}

#[test]
fn present_forwards_dirty_rects_and_epoch_to_display_output() {
    let fake = FakeDisplayOutput::new(1920, 1080, 3);
    let mut compositor = Compositor::new(fake.clone());
    let rects = [
        RectU32 {
            x: 10,
            y: 20,
            width: 100,
            height: 50,
        },
        RectU32 {
            x: 500,
            y: 300,
            width: 240,
            height: 120,
        },
    ];

    assert_eq!(compositor.surface_epoch(), 3);
    assert_eq!(compositor.present(&rects), Ok(()));

    let frames = fake.frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].epoch, 3);
    assert_eq!(frames[0].dirty_rects, rects);
    assert_eq!(frames[0].interop, None);
}

#[test]
fn context_reset_updates_epoch_and_clears_stale_video_token() {
    let fake = FakeDisplayOutput::new(1920, 1080, 1);
    let mut compositor = Compositor::new(fake.clone());
    let dirty = [full_hd_rect()];

    let old_token = VideoInteropToken::new(1, 1);
    compositor.set_mode(CompositorMode::VideoOnly);
    compositor.set_video_token(Some(old_token));
    assert_eq!(compositor.present(&dirty), Ok(()));

    let new_vp = compositor.handle_context_reset(2);
    assert_eq!(new_vp.surface_epoch, 2);
    assert_eq!(compositor.surface_epoch(), 2);
    assert_eq!(compositor.video_token(), None);

    // Next present after reset uses epoch 2 with no stale video token
    assert_eq!(compositor.present(&dirty), Ok(()));

    // Fresh token bound to epoch 2 succeeds
    let fresh_token = VideoInteropToken::new(2, 2);
    compositor.set_video_token(Some(fresh_token));
    assert_eq!(compositor.present(&dirty), Ok(()));

    let frames = fake.frames();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].epoch, 1);
    assert_eq!(frames[0].interop, Some(old_token));
    assert_eq!(frames[1].epoch, 2);
    assert_eq!(frames[1].interop, None);
    assert_eq!(frames[2].epoch, 2);
    assert_eq!(frames[2].interop, Some(fresh_token));
}

#[test]
fn present_propagates_surface_error_from_display_output() {
    let fake = FakeDisplayOutput::new(1920, 1080, 1);
    fake.fail_next_present(SurfaceError::ContextReset { new_epoch: 5 });

    let mut compositor = Compositor::new(fake.clone());
    let err = compositor
        .present(&[full_hd_rect()])
        .expect_err("display output error must propagate");

    assert_eq!(err, SurfaceError::ContextReset { new_epoch: 5 });
    assert!(fake.frames().is_empty());
}
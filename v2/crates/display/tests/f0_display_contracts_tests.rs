//! Wave 0 (`F0`) contract tests for `display`.
//!
//! Verifies:
//! - `display::CompositorMode` re-exports `contracts::display::CompositorMode`
//! - `display::{VideoRenderBridge, VideoRenderTarget, GlProcResolver}` exist
//! - `VideoInteropToken` stays `Copy { handle: u64, surface_epoch: u64 }`
//! - `DisplayOutput::present_frame` enforces the unified signature with `CompositorMode`

use std::sync::Mutex;

use contracts::common::RectU32;
use contracts::display::{SurfaceError, ViewportSpec};
use display::{
    CompositorMode, DisplayOutput, GlProcResolver, VideoInteropToken, VideoRenderBridge,
    VideoRenderTarget,
};

fn assert_send_sync_obj<T: ?Sized + Send + Sync>() {}

fn assert_copy<T: Copy>() {}

#[derive(Default)]
struct RecordingDisplayOutput {
    presents: Mutex<Vec<(u64, CompositorMode, Vec<RectU32>, Option<VideoInteropToken>)>>,
}

impl DisplayOutput for RecordingDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        ViewportSpec {
            width: 1920,
            height: 1080,
            surface_epoch: 1,
        }
    }

    fn present_frame(
        &self,
        epoch: u64,
        mode: CompositorMode,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        self.presents
            .lock()
            .expect("lock presents")
            .push((epoch, mode, dirty_rects.to_vec(), interop.copied()));
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        ViewportSpec {
            width: 1920,
            height: 1080,
            surface_epoch: new_epoch,
        }
    }
}

#[test]
fn display_reexports_contracts_compositor_mode() {
    let mode: contracts::display::CompositorMode = CompositorMode::VideoWithOsd;
    assert_eq!(mode, contracts::display::CompositorMode::VideoWithOsd);
    assert_eq!(CompositorMode::UiOnly, contracts::display::CompositorMode::UiOnly);
    assert_eq!(
        CompositorMode::VideoOnly,
        contracts::display::CompositorMode::VideoOnly
    );
}

#[test]
fn video_interop_token_remains_copy_handle_and_epoch() {
    assert_copy::<VideoInteropToken>();
    let token = VideoInteropToken::new(42, 7);
    let copied = token;
    assert_eq!(copied.handle(), 42);
    assert_eq!(copied.surface_epoch(), 7);
    assert!(copied.is_valid_for_epoch(7));
    assert!(!copied.is_valid_for_epoch(8));
}

#[test]
fn video_render_bridge_target_and_resolver_exist() {
    assert_send_sync_obj::<dyn VideoRenderBridge>();

    let _render_fn: fn(&dyn VideoRenderBridge, VideoRenderTarget) -> Result<bool, SurfaceError> =
        |bridge, target| VideoRenderBridge::render_video(bridge, target);

    let _check_target = |target: VideoRenderTarget| match target {
        VideoRenderTarget::GlFbo { .. } => true,
        VideoRenderTarget::SwRgba { .. } => false,
    };

    let _resolver_slot: Option<GlProcResolver> = None;
    assert!(_resolver_slot.is_none());
}

#[test]
fn display_output_present_frame_enforces_unified_signature() {
    let output = RecordingDisplayOutput::default();
    let token = VideoInteropToken::new(9, 1);
    let rect = RectU32 {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };

    output
        .present_frame(1, CompositorMode::UiOnly, &[rect], None)
        .expect("present UiOnly");
    output
        .present_frame(1, CompositorMode::VideoOnly, &[rect], Some(&token))
        .expect("present VideoOnly");
    output
        .present_frame(1, CompositorMode::VideoWithOsd, &[rect], Some(&token))
        .expect("present VideoWithOsd");

    let recorded = output.presents.lock().expect("lock presents");
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].1, CompositorMode::UiOnly);
    assert_eq!(recorded[0].3, None);
    assert_eq!(recorded[1].1, CompositorMode::VideoOnly);
    assert_eq!(recorded[1].3, Some(token));
    assert_eq!(recorded[2].1, CompositorMode::VideoWithOsd);
    assert_eq!(recorded[2].3, Some(token));
}

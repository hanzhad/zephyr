//! [test-writer] Executable tests for M3a `player-mpv` VideoRenderBridge (GL + SW).
//!
//! Expected public contract in `player_mpv::render_bridge`:
//! - `pub type RenderContextHandle = usize;`
//! - `pub trait RenderContextApi: Send + Sync`:
//!     - `fn create_context(&self, target_kind: &str) -> Result<RenderContextHandle, SurfaceError>;`
//!     - `fn free_context(&self, ctx: RenderContextHandle);`
//!     - `fn has_frame(&self, ctx: RenderContextHandle) -> bool;`
//!     - `fn render_frame(&self, ctx: RenderContextHandle, target: &VideoRenderTarget) -> Result<bool, SurfaceError>;`
//!     - `fn clear_frame(&self, ctx: RenderContextHandle);`
//! - `pub struct MpvVideoRenderBridge` (implements `display::VideoRenderBridge`):
//!     - `pub fn new(api: Arc<dyn RenderContextApi>) -> Self`
//!     - `pub fn attach_gl(&self) -> Result<(), SurfaceError>`
//!     - `pub fn attach_sw(&self) -> Result<(), SurfaceError>`
//!     - `pub fn has_frame(&self) -> bool`
//!     - `pub fn clear_frame(&self)`
//!     - `pub fn reset(&self)`
//!
//! Note: `VideoRenderBridge` and `VideoRenderTarget` live in crate `display`
//! (`v2/crates/display/src/lib.rs`), and `SurfaceError` lives in
//! `contracts::display::SurfaceError`.

use std::sync::{Arc, Mutex};

use contracts::display::SurfaceError;
use display::{VideoRenderBridge, VideoRenderTarget};
use player_mpv::render_bridge::{MpvVideoRenderBridge, RenderContextApi, RenderContextHandle};

#[derive(Default)]
struct FakeRenderState {
    next_handle: RenderContextHandle,
    created: Vec<(RenderContextHandle, String)>,
    freed: Vec<RenderContextHandle>,
    rendered: Vec<(RenderContextHandle, String, u32, u32)>,
    cleared: Vec<RenderContextHandle>,
    frame_ready: bool,
    fail_create_with: Option<SurfaceError>,
    fail_render_with: Option<SurfaceError>,
}

#[derive(Clone, Default)]
struct FakeRenderApi {
    state: Arc<Mutex<FakeRenderState>>,
}

impl FakeRenderApi {
    fn new() -> Self {
        Self::default()
    }

    fn set_frame_ready(&self, ready: bool) {
        self.state.lock().unwrap().frame_ready = ready;
    }

    fn set_fail_create(&self, err: Option<SurfaceError>) {
        self.state.lock().unwrap().fail_create_with = err;
    }

    fn set_fail_render(&self, err: Option<SurfaceError>) {
        self.state.lock().unwrap().fail_render_with = err;
    }

    fn created(&self) -> Vec<(RenderContextHandle, String)> {
        self.state.lock().unwrap().created.clone()
    }

    fn freed(&self) -> Vec<RenderContextHandle> {
        self.state.lock().unwrap().freed.clone()
    }

    fn rendered(&self) -> Vec<(RenderContextHandle, String, u32, u32)> {
        self.state.lock().unwrap().rendered.clone()
    }

    fn cleared(&self) -> Vec<RenderContextHandle> {
        self.state.lock().unwrap().cleared.clone()
    }
}

impl RenderContextApi for FakeRenderApi {
    fn create_context(&self, target_kind: &str) -> Result<RenderContextHandle, SurfaceError> {
        let mut s = self.state.lock().unwrap();
        if let Some(err) = s.fail_create_with.clone() {
            return Err(err);
        }
        s.next_handle += 1;
        let handle = s.next_handle;
        s.created.push((handle, target_kind.to_string()));
        Ok(handle)
    }

    fn free_context(&self, ctx: RenderContextHandle) {
        self.state.lock().unwrap().freed.push(ctx);
    }

    fn has_frame(&self, _ctx: RenderContextHandle) -> bool {
        self.state.lock().unwrap().frame_ready
    }

    fn render_frame(
        &self,
        ctx: RenderContextHandle,
        target: &VideoRenderTarget,
    ) -> Result<bool, SurfaceError> {
        let mut s = self.state.lock().unwrap();
        if let Some(err) = s.fail_render_with.clone() {
            return Err(err);
        }
        if !s.frame_ready {
            return Ok(false);
        }
        let (kind, w, h) = match target {
            VideoRenderTarget::GlFbo { width, height, .. } => ("opengl", *width, *height),
            VideoRenderTarget::SwRgba { width, height, .. } => ("sw", *width, *height),
        };
        s.rendered.push((ctx, kind.to_string(), w, h));
        Ok(true)
    }

    fn clear_frame(&self, ctx: RenderContextHandle) {
        let mut s = self.state.lock().unwrap();
        s.frame_ready = false;
        s.cleared.push(ctx);
    }
}

fn valid_sw_target(width: u32, height: u32) -> VideoRenderTarget {
    let stride = width * 4;
    let pixels = vec![0u8; (stride * height) as usize];
    VideoRenderTarget::SwRgba {
        pixels,
        width,
        height,
        stride,
    }
}

#[test]
fn implements_display_video_render_bridge_trait_object() {
    fn assert_send_sync_bridge<T: VideoRenderBridge + Send + Sync + 'static>() {}
    assert_send_sync_bridge::<MpvVideoRenderBridge>();

    let api = FakeRenderApi::new();
    let bridge: Arc<dyn VideoRenderBridge> = Arc::new(MpvVideoRenderBridge::new(Arc::new(api)));
    let err = bridge
        .render_video(VideoRenderTarget::GlFbo {
            fbo: 0,
            width: 1280,
            height: 720,
        })
        .unwrap_err();
    assert_eq!(err, SurfaceError::DeviceLost);
}

#[test]
fn gl_fbo_attach_has_frame_render_clear_and_drop() {
    let api = FakeRenderApi::new();
    {
        let bridge = MpvVideoRenderBridge::new(Arc::new(api.clone()));
        assert!(!bridge.has_frame());

        bridge.attach_gl().expect("attach_gl should succeed");
        assert_eq!(api.created(), vec![(1, "opengl".to_string())]);
        assert!(!bridge.has_frame());

        // No frame ready -> Ok(false), backend records no draw.
        let drew_empty = bridge
            .render_video(VideoRenderTarget::GlFbo {
                fbo: 7,
                width: 1280,
                height: 720,
            })
            .expect("render_video with no frame should return Ok(false)");
        assert!(!drew_empty);
        assert!(api.rendered().is_empty());

        // Frame ready -> Ok(true), backend records draw.
        api.set_frame_ready(true);
        assert!(bridge.has_frame());
        let drew = bridge
            .render_video(VideoRenderTarget::GlFbo {
                fbo: 7,
                width: 1280,
                height: 720,
            })
            .expect("render_video with ready frame should succeed");
        assert!(drew);
        assert_eq!(api.rendered(), vec![(1, "opengl".to_string(), 1280, 720)]);

        // Clear frame -> resets ready state and returns Ok(false) on subsequent render.
        bridge.clear_frame();
        assert_eq!(api.cleared(), vec![1]);
        assert!(!bridge.has_frame());
        let drew_after_clear = bridge
            .render_video(VideoRenderTarget::GlFbo {
                fbo: 7,
                width: 1280,
                height: 720,
            })
            .expect("render_video after clear_frame should return Ok(false)");
        assert!(!drew_after_clear);
    }

    // Native context freed exactly once on Drop.
    assert_eq!(api.freed(), vec![1]);
}

#[test]
fn sw_rgba_attach_render_and_drop() {
    let api = FakeRenderApi::new();
    {
        let bridge = MpvVideoRenderBridge::new(Arc::new(api.clone()));
        bridge.attach_sw().expect("attach_sw should succeed");
        assert_eq!(api.created(), vec![(1, "sw".to_string())]);

        api.set_frame_ready(true);
        assert!(bridge.has_frame());

        let drew = bridge
            .render_video(valid_sw_target(16, 8))
            .expect("SW render_video should succeed");
        assert!(drew);
        assert_eq!(api.rendered(), vec![(1, "sw".to_string(), 16, 8)]);
    }

    assert_eq!(api.freed(), vec![1]);
}

#[test]
fn render_video_rejects_invalid_gl_and_sw_dimensions() {
    let api = FakeRenderApi::new();
    let bridge = MpvVideoRenderBridge::new(Arc::new(api.clone()));
    bridge.attach_gl().expect("attach_gl");
    api.set_frame_ready(true);

    for bad_gl in [
        VideoRenderTarget::GlFbo {
            fbo: 0,
            width: 0,
            height: 720,
        },
        VideoRenderTarget::GlFbo {
            fbo: 0,
            width: 1280,
            height: 0,
        },
    ] {
        let err = bridge.render_video(bad_gl).unwrap_err();
        assert!(
            matches!(err, SurfaceError::UploadFailed { .. }),
            "expected UploadFailed for invalid GL dimensions, got {err:?}"
        );
    }

    bridge.attach_sw().expect("attach_sw");
    for bad_sw in [
        VideoRenderTarget::SwRgba {
            pixels: vec![0; 64],
            width: 0,
            height: 4,
            stride: 16,
        },
        VideoRenderTarget::SwRgba {
            pixels: vec![0; 64],
            width: 4,
            height: 0,
            stride: 16,
        },
        VideoRenderTarget::SwRgba {
            pixels: vec![0; 64],
            width: 4,
            height: 4,
            stride: 8, // stride < width * 4
        },
        VideoRenderTarget::SwRgba {
            pixels: vec![0; 16], // smaller than stride * height
            width: 4,
            height: 4,
            stride: 16,
        },
    ] {
        let err = bridge.render_video(bad_sw).unwrap_err();
        assert!(
            matches!(err, SurfaceError::UploadFailed { .. }),
            "expected UploadFailed for invalid SW target, got {err:?}"
        );
    }

    assert!(api.rendered().is_empty());
}

#[test]
fn render_video_rejects_missing_context_and_target_kind_mismatch() {
    let api = FakeRenderApi::new();
    let bridge = MpvVideoRenderBridge::new(Arc::new(api.clone()));

    // No context: clear_frame is a safe no-op, render_video returns DeviceLost.
    bridge.clear_frame();
    assert!(api.cleared().is_empty());
    assert_eq!(
        bridge.render_video(valid_sw_target(4, 4)).unwrap_err(),
        SurfaceError::DeviceLost
    );

    // GL context cannot render into SwRgba target.
    bridge.attach_gl().expect("attach_gl");
    api.set_frame_ready(true);
    let err = bridge.render_video(valid_sw_target(4, 4)).unwrap_err();
    assert!(
        matches!(err, SurfaceError::UploadFailed { .. }),
        "expected UploadFailed on GL/SW mismatch, got {err:?}"
    );

    // SW context cannot render into GlFbo target.
    bridge.attach_sw().expect("attach_sw");
    let err = bridge
        .render_video(VideoRenderTarget::GlFbo {
            fbo: 0,
            width: 640,
            height: 360,
        })
        .unwrap_err();
    assert!(
        matches!(err, SurfaceError::UploadFailed { .. }),
        "expected UploadFailed on SW/GL mismatch, got {err:?}"
    );
}

#[test]
fn reattach_reset_and_create_failure_free_previous_context_without_leak() {
    let api = FakeRenderApi::new();
    {
        let bridge = MpvVideoRenderBridge::new(Arc::new(api.clone()));
        bridge.attach_gl().expect("first attach_gl");
        assert_eq!(api.created(), vec![(1, "opengl".to_string())]);
        assert!(api.freed().is_empty());

        // Switching to SW frees GL handle 1 before creating handle 2.
        bridge.attach_sw().expect("attach_sw replaces gl");
        assert_eq!(api.freed(), vec![1]);
        assert_eq!(
            api.created(),
            vec![(1, "opengl".to_string()), (2, "sw".to_string())]
        );

        // Failing attach_gl frees previous handle 2 and leaves no active context.
        api.set_fail_create(Some(SurfaceError::UploadFailed {
            message: "gl init failed".to_string(),
        }));
        let err = bridge.attach_gl().unwrap_err();
        assert_eq!(
            err,
            SurfaceError::UploadFailed {
                message: "gl init failed".to_string()
            }
        );
        assert_eq!(api.freed(), vec![1, 2]);
        assert!(!bridge.has_frame());
        assert_eq!(
            bridge.render_video(valid_sw_target(4, 4)).unwrap_err(),
            SurfaceError::DeviceLost
        );

        // Reset when empty is a safe no-op.
        bridge.reset();
        assert_eq!(api.freed(), vec![1, 2]);

        // Re-attach then explicit reset frees handle 3 once.
        api.set_fail_create(None);
        bridge.attach_gl().expect("reattach gl");
        assert_eq!(api.created().len(), 3);
        bridge.reset();
        assert_eq!(api.freed(), vec![1, 2, 3]);
        assert!(!bridge.has_frame());
    }

    // Drop after reset does not double-free handle 3.
    assert_eq!(api.freed(), vec![1, 2, 3]);
}

#[test]
fn drop_without_context_does_not_call_free() {
    let api = FakeRenderApi::new();
    {
        let _bridge = MpvVideoRenderBridge::new(Arc::new(api.clone()));
    }
    assert!(api.created().is_empty());
    assert!(api.freed().is_empty());
}

#[test]
fn backend_render_error_propagates() {
    let api = FakeRenderApi::new();
    let bridge = MpvVideoRenderBridge::new(Arc::new(api.clone()));
    bridge.attach_gl().expect("attach_gl");
    api.set_frame_ready(true);
    api.set_fail_render(Some(SurfaceError::ContextReset { new_epoch: 42 }));

    let err = bridge
        .render_video(VideoRenderTarget::GlFbo {
            fbo: 1,
            width: 320,
            height: 240,
        })
        .unwrap_err();
    assert_eq!(err, SurfaceError::ContextReset { new_epoch: 42 });
}

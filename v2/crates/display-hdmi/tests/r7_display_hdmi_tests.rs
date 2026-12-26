//! Acceptance tests for Wave 3 slice `R7` (`display-hdmi`):
//!
//! - `DisplaySurfacePort` implementation on `HdmiDisplayOutput`
//! - `64 MiB` GPU LRU texture cache evicting oldest `Asset` before `GlyphAtlas`
//! - 3-mode compositing via `DisplayOutput::present_frame(epoch, mode, dirty_rects, interop)`:
//!   - `UiOnly`: skips `VideoRenderBridge`, zero residual video draws
//!   - `VideoOnly`: invokes `VideoRenderBridge`, zero UI draws
//!   - `VideoWithOsd`: invokes `VideoRenderBridge` strictly beneath UI draws
//! - `SurfaceError::ContextReset { new_epoch }` evicting stale textures cleanly
//!
//! Law 3: `display-hdmi` depends exclusively on `hal-drm-egl` rather than raw
//! DRM/GBM/EGL bindings.
//!
//! Expected R7 public API additions on `display_hdmi`:
//!
//! ```rust
//! use std::sync::Arc;
//! use contracts::display::{DisplaySurfacePort, TextureKey};
//! use display::VideoRenderBridge;
//! use hal_drm_egl::{DrmDisplayBackend, GlesApi};
//!
//! pub const GPU_TEXTURE_CACHE_BUDGET_BYTES: usize = 64 * 1024 * 1024;
//!
//! impl HdmiDisplayOutput {
//!     pub fn with_compositor(
//!         backend: Arc<dyn DrmDisplayBackend>,
//!         gles: Arc<dyn GlesApi>,
//!         video_bridge: Option<Arc<dyn VideoRenderBridge>>,
//!     ) -> Self;
//!
//!     pub fn with_compositor_and_budget(
//!         backend: Arc<dyn DrmDisplayBackend>,
//!         gles: Arc<dyn GlesApi>,
//!         video_bridge: Option<Arc<dyn VideoRenderBridge>>,
//!         max_cache_bytes: usize,
//!     ) -> Self;
//!
//!     pub fn cache_budget_bytes(&self) -> usize;
//!     pub fn cache_used_bytes(&self) -> usize;
//!     pub fn contains_texture(&self, key: &TextureKey) -> bool;
//! }
//!
//! impl DisplaySurfacePort for HdmiDisplayOutput { /* ... */ }
//! ```

use std::sync::{Arc, Mutex};

use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::display::{
    ColorRgba, DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame,
    UvRect,
};
use display::{CompositorMode, DisplayOutput, VideoInteropToken, VideoRenderBridge, VideoRenderTarget};
use display_hdmi::{HdmiDisplayOutput, GPU_TEXTURE_CACHE_BUDGET_BYTES};
use hal_drm_egl::{DrmError, FakeDrmBackend, GlesApi};

#[derive(Clone, Debug, PartialEq, Eq)]
enum RenderEvent {
    Video,
    UiDraw(String),
}

struct RecordingGles {
    next_tex_id: Mutex<u32>,
    deleted_textures: Mutex<Vec<u32>>,
    events: Arc<Mutex<Vec<RenderEvent>>>,
}

impl RecordingGles {
    fn new(events: Arc<Mutex<Vec<RenderEvent>>>) -> Self {
        Self {
            next_tex_id: Mutex::new(1),
            deleted_textures: Mutex::new(Vec::new()),
            events,
        }
    }

    fn deleted_textures(&self) -> Vec<u32> {
        self.deleted_textures.lock().expect("deleted_textures lock").clone()
    }
}

impl GlesApi for RecordingGles {
    fn gen_texture(&self) -> Result<u32, DrmError> {
        let mut next = self.next_tex_id.lock().expect("next_tex_id lock");
        let id = *next;
        *next = next.saturating_add(1);
        Ok(id)
    }

    fn bind_texture(&self, _texture_id: u32) {}

    fn pixel_storei(&self, _pname: u32, _param: i32) {}

    fn tex_image_2d(
        &self,
        _width: u32,
        _height: u32,
        _format: u32,
        _pixels: &[u8],
    ) -> Result<(), DrmError> {
        Ok(())
    }

    fn use_program(&self, _program_name: &str) {}

    fn set_uniform_f32(&self, _name: &str, _value: f32) {}

    fn delete_texture(&self, texture_id: u32) {
        self.deleted_textures
            .lock()
            .expect("deleted_textures lock")
            .push(texture_id);
    }

    fn set_scissor(&self, _x: i32, _y: i32, _width: i32, _height: i32) {}

    fn enable_scissor(&self, _enabled: bool) {}

    fn draw_quad(&self, op_kind: &str, _dst: RectU32, _color: ColorRgba) {
        self.events
            .lock()
            .expect("events lock")
            .push(RenderEvent::UiDraw(op_kind.to_string()));
    }
}

struct RecordingVideoBridge {
    calls: Mutex<usize>,
    events: Arc<Mutex<Vec<RenderEvent>>>,
}

impl RecordingVideoBridge {
    fn new(events: Arc<Mutex<Vec<RenderEvent>>>) -> Self {
        Self {
            calls: Mutex::new(0),
            events,
        }
    }

    fn call_count(&self) -> usize {
        *self.calls.lock().expect("calls lock")
    }
}

impl VideoRenderBridge for RecordingVideoBridge {
    fn render_video(&self, _target: VideoRenderTarget) -> Result<bool, SurfaceError> {
        let mut calls = self.calls.lock().expect("calls lock");
        *calls = calls.saturating_add(1);
        self.events.lock().expect("events lock").push(RenderEvent::Video);
        Ok(true)
    }
}

fn asset_key(id: &str) -> TextureKey {
    TextureKey::Asset {
        id: AssetId(id.to_string()),
        variant: AssetVariant::Poster,
    }
}

fn make_frame(epoch: u64, ops: Vec<DrawOp>) -> UiFrame {
    UiFrame {
        frame_id: epoch,
        surface_epoch: epoch,
        viewport: RectU32 {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        },
        dirty_rects: vec![RectU32 {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        }],
        ops,
    }
}

fn sample_rect_op() -> DrawOp {
    DrawOp::Rect {
        dst: RectU32 {
            x: 32,
            y: 32,
            width: 200,
            height: 120,
        },
        color: ColorRgba {
            r: 20,
            g: 140,
            b: 240,
            a: 255,
        },
        radius: 8.0,
    }
}

fn assert_surface_port<T: DisplayOutput + DisplaySurfacePort + Send + Sync>() {}

#[test]
fn hdmi_output_implements_display_surface_port_and_default_64mib_budget() {
    assert_surface_port::<HdmiDisplayOutput>();
    assert_eq!(GPU_TEXTURE_CACHE_BUDGET_BYTES, 64 * 1024 * 1024);

    let events = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(FakeDrmBackend::new(1280, 720));
    let gl = Arc::new(RecordingGles::new(events));
    let output = HdmiDisplayOutput::with_compositor(backend, gl, None);

    assert_eq!(output.cache_budget_bytes(), GPU_TEXTURE_CACHE_BUDGET_BYTES);
    assert_eq!(output.cache_used_bytes(), 0);
}

#[test]
fn texture_cache_evicts_oldest_asset_before_glyph_atlas() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(FakeDrmBackend::new(1280, 720));
    let gl = Arc::new(RecordingGles::new(events));
    let output = HdmiDisplayOutput::with_compositor_and_budget(backend, gl.clone(), None, 2048);

    let glyph = TextureKey::GlyphAtlas(0);
    let a1 = asset_key("poster-1");
    let a2 = asset_key("poster-2");
    let a3 = asset_key("poster-3");
    let a4 = asset_key("poster-4");

    // GlyphAtlas(0) is 512 bytes (Alpha8: 32x16x1), uploaded first (oldest overall).
    output
        .upload_texture(1, glyph.clone(), 32, 16, TextureFormat::Alpha8, vec![0xFFu8; 512].into())
        .expect("upload glyph atlas");
    // Three assets of 512 bytes each (Rgba8: 16x8x4). Total = 2048 bytes.
    for key in [&a1, &a2, &a3] {
        output
            .upload_texture(1, key.clone(), 16, 8, TextureFormat::Rgba8, vec![0xAAu8; 512].into())
            .expect("upload asset");
    }

    assert_eq!(output.cache_used_bytes(), 2048);
    assert!(output.contains_texture(&glyph));
    assert!(output.contains_texture(&a1));
    assert!(output.contains_texture(&a2));
    assert!(output.contains_texture(&a3));
    assert!(gl.deleted_textures().is_empty());

    // Exceed budget by 512 bytes: must evict oldest Asset (`a1`), NOT GlyphAtlas(0).
    output
        .upload_texture(1, a4.clone(), 16, 8, TextureFormat::Rgba8, vec![0xBBu8; 512].into())
        .expect("upload a4");

    assert_eq!(output.cache_used_bytes(), 2048);
    assert!(output.contains_texture(&glyph), "GlyphAtlas must survive Asset eviction");
    assert!(!output.contains_texture(&a1), "oldest Asset must be evicted first");
    assert!(output.contains_texture(&a2));
    assert!(output.contains_texture(&a3));
    assert!(output.contains_texture(&a4));
    assert_eq!(gl.deleted_textures().len(), 1);
}

#[test]
fn texture_cache_lru_order_respects_recent_usage_before_eviction() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(FakeDrmBackend::new(1280, 720));
    let gl = Arc::new(RecordingGles::new(events));
    let output = HdmiDisplayOutput::with_compositor_and_budget(backend, gl, None, 1024);

    let a1 = asset_key("recent-1");
    let a2 = asset_key("stale-2");
    let a3 = asset_key("incoming-3");

    output
        .upload_texture(1, a1.clone(), 16, 8, TextureFormat::Rgba8, vec![1u8; 512].into())
        .expect("upload a1");
    output
        .upload_texture(1, a2.clone(), 16, 8, TextureFormat::Rgba8, vec![2u8; 512].into())
        .expect("upload a2");

    // Touch `a1` by submitting and presenting a UiFrame that draws it.
    let frame = make_frame(
        1,
        vec![DrawOp::TexturedQuad {
            key: a1.clone(),
            src_uv: UvRect {
                u0: 0.0,
                v0: 0.0,
                u1: 1.0,
                v1: 1.0,
            },
            dst: RectU32 {
                x: 0,
                y: 0,
                width: 64,
                height: 64,
            },
            tint: ColorRgba {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            },
        }],
    );
    output.submit_ui_frame(frame).expect("submit ui frame");
    output
        .present_frame(1, CompositorMode::UiOnly, &[], None)
        .expect("present ui frame");

    // Uploading `a3` must evict `a2` (LRU), keeping recently used `a1`.
    output
        .upload_texture(1, a3.clone(), 16, 8, TextureFormat::Rgba8, vec![3u8; 512].into())
        .expect("upload a3");

    assert_eq!(output.cache_used_bytes(), 1024);
    assert!(output.contains_texture(&a1), "recently used Asset must remain cached");
    assert!(!output.contains_texture(&a2), "least recently used Asset must be evicted");
    assert!(output.contains_texture(&a3));
}

#[test]
fn texture_cache_evicts_glyph_atlas_only_when_no_assets_remain() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(FakeDrmBackend::new(1280, 720));
    let gl = Arc::new(RecordingGles::new(events));
    let output = HdmiDisplayOutput::with_compositor_and_budget(backend, gl, None, 1024);

    let g0 = TextureKey::GlyphAtlas(0);
    let g1 = TextureKey::GlyphAtlas(1);
    let g2 = TextureKey::GlyphAtlas(2);
    let a1 = asset_key("evict-me");

    output
        .upload_texture(1, g0.clone(), 32, 16, TextureFormat::Alpha8, vec![1u8; 512].into())
        .expect("upload g0");
    output
        .upload_texture(1, a1.clone(), 16, 8, TextureFormat::Rgba8, vec![2u8; 512].into())
        .expect("upload a1");

    // Uploading g1 evicts Asset `a1` first, keeping g0.
    output
        .upload_texture(1, g1.clone(), 32, 16, TextureFormat::Alpha8, vec![3u8; 512].into())
        .expect("upload g1");
    assert!(output.contains_texture(&g0));
    assert!(output.contains_texture(&g1));
    assert!(!output.contains_texture(&a1));

    // Uploading g2 with zero Assets left must evict oldest GlyphAtlas (`g0`).
    output
        .upload_texture(1, g2.clone(), 32, 16, TextureFormat::Alpha8, vec![4u8; 512].into())
        .expect("upload g2");
    assert_eq!(output.cache_used_bytes(), 1024);
    assert!(!output.contains_texture(&g0));
    assert!(output.contains_texture(&g1));
    assert!(output.contains_texture(&g2));
}

#[test]
fn present_frame_ui_only_skips_video_bridge_and_draws_ui() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(FakeDrmBackend::new(1280, 720));
    let gl = Arc::new(RecordingGles::new(events.clone()));
    let video = Arc::new(RecordingVideoBridge::new(events.clone()));
    let output = HdmiDisplayOutput::with_compositor(backend.clone(), gl, Some(video.clone()));

    output
        .submit_ui_frame(make_frame(1, vec![sample_rect_op()]))
        .expect("submit ui frame");

    let token = VideoInteropToken::new(0x1111, 1);
    output
        .present_frame(1, CompositorMode::UiOnly, &[], Some(&token))
        .expect("present UiOnly");

    let log = events.lock().expect("events lock").clone();
    assert_eq!(video.call_count(), 0, "UiOnly must skip VideoRenderBridge");
    assert!(
        !log.iter().any(|ev| matches!(ev, RenderEvent::Video)),
        "UiOnly must emit zero residual video draws"
    );
    assert!(
        log.iter().any(|ev| matches!(ev, RenderEvent::UiDraw(_))),
        "UiOnly must emit UI draw ops"
    );
    assert_eq!(backend.swap_count(), 1);
}

#[test]
fn present_frame_video_only_invokes_video_bridge_with_zero_ui_draws() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(FakeDrmBackend::new(1280, 720));
    let gl = Arc::new(RecordingGles::new(events.clone()));
    let video = Arc::new(RecordingVideoBridge::new(events.clone()));
    let output = HdmiDisplayOutput::with_compositor(backend.clone(), gl, Some(video.clone()));

    output
        .submit_ui_frame(make_frame(1, vec![sample_rect_op()]))
        .expect("submit ui frame");

    let token = VideoInteropToken::new(0x2222, 1);
    output
        .present_frame(1, CompositorMode::VideoOnly, &[], Some(&token))
        .expect("present VideoOnly");

    let log = events.lock().expect("events lock").clone();
    assert_eq!(video.call_count(), 1, "VideoOnly must invoke VideoRenderBridge");
    assert_eq!(
        log.iter()
            .filter(|ev| matches!(ev, RenderEvent::UiDraw(_)))
            .count(),
        0,
        "VideoOnly must emit zero UI draws"
    );
    assert_eq!(backend.swap_count(), 1);
}

#[test]
fn present_frame_video_with_osd_invokes_video_bridge_beneath_ui_draws() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(FakeDrmBackend::new(1280, 720));
    let gl = Arc::new(RecordingGles::new(events.clone()));
    let video = Arc::new(RecordingVideoBridge::new(events.clone()));
    let output = HdmiDisplayOutput::with_compositor(backend.clone(), gl, Some(video.clone()));

    output
        .submit_ui_frame(make_frame(1, vec![sample_rect_op()]))
        .expect("submit ui frame");

    let token = VideoInteropToken::new(0x3333, 1);
    output
        .present_frame(1, CompositorMode::VideoWithOsd, &[], Some(&token))
        .expect("present VideoWithOsd");

    let log = events.lock().expect("events lock").clone();
    let video_idx = log
        .iter()
        .position(|ev| matches!(ev, RenderEvent::Video))
        .expect("VideoWithOsd must invoke VideoRenderBridge");
    let first_ui_idx = log
        .iter()
        .position(|ev| matches!(ev, RenderEvent::UiDraw(_)))
        .expect("VideoWithOsd must emit UI draws");

    assert_eq!(video.call_count(), 1);
    assert!(
        video_idx < first_ui_idx,
        "VideoWithOsd must render video strictly beneath UI draws, got {log:?}"
    );
    assert_eq!(backend.swap_count(), 1);
}

#[test]
fn context_reset_evicts_stale_textures_and_rejects_stale_epoch_uploads() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(FakeDrmBackend::new(1280, 720));
    let gl = Arc::new(RecordingGles::new(events));
    let output = HdmiDisplayOutput::with_compositor(backend, gl.clone(), None);

    let g0 = TextureKey::GlyphAtlas(0);
    let a1 = asset_key("stale-poster");

    output
        .upload_texture(1, g0.clone(), 32, 16, TextureFormat::Alpha8, vec![0xFFu8; 512].into())
        .expect("upload glyph at epoch 1");
    output
        .upload_texture(1, a1.clone(), 16, 8, TextureFormat::Rgba8, vec![0xAAu8; 512].into())
        .expect("upload asset at epoch 1");
    assert_eq!(output.cache_used_bytes(), 1024);

    let reset_vp = output.handle_context_reset(2);
    assert_eq!(reset_vp.surface_epoch, 2);
    assert_eq!(output.cache_used_bytes(), 0);
    assert!(!output.contains_texture(&g0));
    assert!(!output.contains_texture(&a1));
    assert_eq!(
        gl.deleted_textures().len(),
        2,
        "context reset must delete all stale GPU textures"
    );

    // Stale epoch uploads and frames fail fast with ContextReset.
    let upload_err = output
        .upload_texture(1, a1.clone(), 16, 8, TextureFormat::Rgba8, vec![0u8; 512].into())
        .expect_err("stale epoch upload must fail");
    assert_eq!(upload_err, SurfaceError::ContextReset { new_epoch: 2 });
    assert_eq!(output.cache_used_bytes(), 0);

    let frame_err = output
        .submit_ui_frame(make_frame(1, vec![sample_rect_op()]))
        .expect_err("stale epoch frame must fail");
    assert_eq!(frame_err, SurfaceError::ContextReset { new_epoch: 2 });

    // Re-uploading at the new epoch succeeds cleanly.
    output
        .upload_texture(2, g0.clone(), 32, 16, TextureFormat::Alpha8, vec![0xFFu8; 512].into())
        .expect("re-upload glyph at epoch 2");
    assert_eq!(output.cache_used_bytes(), 512);
    assert!(output.contains_texture(&g0));
}

#[test]
fn upload_texture_rejects_invalid_payload_size_or_zero_dims() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let backend = Arc::new(FakeDrmBackend::new(1280, 720));
    let gl = Arc::new(RecordingGles::new(events));
    let output = HdmiDisplayOutput::with_compositor(backend, gl, None);

    assert!(matches!(
        output.upload_texture(1, asset_key("zero-w"), 0, 8, TextureFormat::Rgba8, vec![].into()),
        Err(SurfaceError::UploadFailed { .. })
    ));
    assert!(matches!(
        output.upload_texture(1, asset_key("bad-len"), 4, 4, TextureFormat::Rgba8, vec![0u8; 10].into()),
        Err(SurfaceError::UploadFailed { .. })
    ));
    assert_eq!(output.cache_used_bytes(), 0);
}
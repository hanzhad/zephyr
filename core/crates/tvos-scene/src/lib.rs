//! `tvos-scene` — QuickJS `flushOps` bridge, Taffy layout, headless OpenGL ES / FemtoVG renderer, and `libturbojpeg` preview.

pub mod egl;
pub mod error;
pub mod gbm_kms;
pub mod jpeg;
pub mod quickjs_host;
pub mod renderer;
pub mod scene;
pub mod style;
pub mod text;

use std::path::Path;
use std::sync::mpsc;

pub use egl::HeadlessEglContext;
pub use error::SceneError;
pub use gbm_kms::GbmKmsDisplaySurface;
pub use jpeg::{DEFAULT_PREVIEW_JPEG_QUALITY, build_preview_frame_from_rgba, encode_preview_jpeg};
pub use quickjs_host::QuickJsHost;
pub use renderer::{HeadlessRenderer, MAX_GPU_TEXTURES, MAX_GPU_TEXTURE_BYTES};
pub use scene::{
    CursorOverlayState, DirtyLayoutCache, LayoutBox, NodeType, PREVIEW_HEIGHT, PREVIEW_WIDTH,
    SceneGraph, SceneNode, TV_VIEWPORT_HEIGHT, TV_VIEWPORT_WIDTH,
};
pub use style::{
    ALL_ANIMATED_PROPERTIES, AnimatedProperty, NON_LAYOUT_STYLE_KEYS, PatchField, SceneOp,
    StylePatch, TransitionEntry, ease_out_cubic, interpolate_transition, is_non_layout_style_key,
};
pub use text::{
    DEFAULT_BOLD_FONT_PATH, DEFAULT_FONT_PATH, TextMeasurer, compute_line_height,
    fallback_measure_text_width, layout_text_lines,
};
pub use tvos_protocol::{ClientCommand, ImageProvider, PreviewFrame, TouchDeltaFrame, TvOsHostEvent};

/// Integrated runtime coupling `QuickJsHost`, `SceneGraph`, and `HeadlessRenderer`
/// for M7 daemon / headless verification.
pub struct SceneEngine {
    pub js: QuickJsHost,
    pub scene: SceneGraph,
    pub renderer: HeadlessRenderer,
}

impl SceneEngine {
    pub fn new(command_tx: Option<mpsc::Sender<ClientCommand>>) -> Result<Self, SceneError> {
        let js = QuickJsHost::new(command_tx)?;
        let scene = SceneGraph::default();
        let renderer = HeadlessRenderer::new_1080p(&scene)?;
        Ok(Self {
            js,
            scene,
            renderer,
        })
    }

    pub fn load_bundle_file(&mut self, path: impl AsRef<Path>, now_ms: i64) -> Result<(), SceneError> {
        self.js.set_now_ms(now_ms);
        self.js.eval_file(path)?;
        self.sync_ops_and_layout(now_ms)?;
        Ok(())
    }

    pub fn dispatch_event(&mut self, event: &TvOsHostEvent, now_ms: i64) -> Result<(), SceneError> {
        self.js.set_now_ms(now_ms);
        self.js.dispatch_event(event)?;
        self.sync_ops_and_layout(now_ms)?;
        Ok(())
    }

    pub fn tick(&mut self, now_ms: i64) -> Result<usize, SceneError> {
        let fired = self.js.pump_timers(now_ms)?;
        self.sync_ops_and_layout(now_ms)?;
        Ok(fired)
    }

    pub fn sync_ops_and_layout(&mut self, now_ms: i64) -> Result<(), SceneError> {
        let ops = self.js.drain_ops();
        if !ops.is_empty() {
            self.scene.apply_ops(ops, now_ms);
        }
        self.scene.ensure_layout()?;
        Ok(())
    }

    pub fn render_1080p(
        &mut self,
        image_provider: Option<&dyn ImageProvider>,
        now_ms: i64,
        include_cursor: bool,
    ) -> Result<(), SceneError> {
        self.sync_ops_and_layout(now_ms)?;
        self.renderer
            .render_scene(&mut self.scene, image_provider, now_ms, include_cursor)
    }

    pub fn capture_preview_frame(
        &mut self,
        image_provider: Option<&dyn ImageProvider>,
        now_ms: i64,
        drm_masked: bool,
        timestamp_ms: u32,
    ) -> Result<PreviewFrame, SceneError> {
        self.sync_ops_and_layout(now_ms)?;
        self.renderer.capture_preview_frame(
            &mut self.scene,
            image_provider,
            now_ms,
            drm_masked,
            timestamp_ms,
        )
    }
}

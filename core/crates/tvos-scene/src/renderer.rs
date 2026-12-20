use std::collections::HashMap;
use std::ffi::{CStr, c_void};

use femtovg::imgref::ImgRef;
use femtovg::rgb::RGBA8;
use femtovg::renderer::OpenGl;
use femtovg::{Align, Baseline, Canvas, Color, FontId, ImageFlags, ImageId, Paint, Path};
use glow::HasContext;
use tvos_protocol::{ImageProvider, PreviewFrame, encode_preview_frame};

use crate::egl::HeadlessEglContext;
use crate::error::SceneError;
use crate::gbm_kms::GbmKmsDisplaySurface;
use crate::jpeg::build_preview_frame_from_rgba;
use crate::scene::{
    CursorOverlayState, LayoutBox, NodeType, SceneGraph, SceneNode, TV_VIEWPORT_HEIGHT,
    TV_VIEWPORT_WIDTH, extract_padding,
};
use crate::style::{AnimatedProperty, node_animated_value};
use crate::text::{compute_line_height, layout_text_lines};

struct UiFbo {
    gl: glow::Context,
    fbo: glow::Framebuffer,
    color_tex: glow::Texture,
    stencil_rbo: glow::Renderbuffer,
    width: u32,
    height: u32,
}

impl UiFbo {
    fn new(gl: glow::Context, width: u32, height: u32) -> Result<Self, SceneError> {
        unsafe {
            let color_tex = gl
                .create_texture()
                .map_err(|e| SceneError::Renderer(format!("create_texture: {e}")))?;
            gl.bind_texture(glow::TEXTURE_2D, Some(color_tex));
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width as i32,
                height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);

            let stencil_rbo = gl
                .create_renderbuffer()
                .map_err(|e| SceneError::Renderer(format!("create_renderbuffer: {e}")))?;
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(stencil_rbo));
            gl.renderbuffer_storage(
                glow::RENDERBUFFER,
                glow::STENCIL_INDEX8,
                width as i32,
                height as i32,
            );
            gl.bind_renderbuffer(glow::RENDERBUFFER, None);

            let fbo = gl
                .create_framebuffer()
                .map_err(|e| SceneError::Renderer(format!("create_framebuffer: {e}")))?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(color_tex),
                0,
            );
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::STENCIL_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(stencil_rbo),
            );

            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);

            if status != glow::FRAMEBUFFER_COMPLETE {
                gl.delete_framebuffer(fbo);
                gl.delete_renderbuffer(stencil_rbo);
                gl.delete_texture(color_tex);
                return Err(SceneError::Renderer(format!(
                    "UI FBO incomplete (status=0x{status:x})"
                )));
            }

            Ok(Self {
                gl,
                fbo,
                color_tex,
                stencil_rbo,
                width,
                height,
            })
        }
    }

    fn bind(&self) {
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
        }
    }

    fn read_rgba_bottom_up(&self, buf: &mut [u8]) {
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.read_pixels(
                0,
                0,
                self.width as i32,
                self.height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(buf)),
            );
        }
    }
}

impl Drop for UiFbo {
    fn drop(&mut self) {
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            self.gl.delete_framebuffer(self.fbo);
            self.gl.delete_renderbuffer(self.stencil_rbo);
            self.gl.delete_texture(self.color_tex);
        }
    }
}

/// Maximum number of decoded GPU textures retained in `HeadlessRenderer`.
pub const MAX_GPU_TEXTURES: usize = 32;
/// Maximum total RGBA payload bytes tracked by `HeadlessRenderer`'s GPU texture LRU cache (`8 MiB`).
pub const MAX_GPU_TEXTURE_BYTES: usize = 8 * 1024 * 1024;

struct CachedGpuTexture {
    image_id: ImageId,
    byte_len: usize,
    last_used: u64,
}

#[derive(Default)]
struct GpuImageCache {
    entries: HashMap<String, CachedGpuTexture>,
    total_bytes: usize,
    tick: u64,
}

impl GpuImageCache {
    fn get_touch(&mut self, key: &str) -> Option<ImageId> {
        if let Some(entry) = self.entries.get_mut(key) {
            self.tick = self.tick.wrapping_add(1);
            entry.last_used = self.tick;
            Some(entry.image_id)
        } else {
            None
        }
    }

    fn insert(
        &mut self,
        key: String,
        image_id: ImageId,
        byte_len: usize,
        canvas: &mut Canvas<OpenGl>,
    ) {
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_len);
            canvas.delete_image(old.image_id);
        }

        while !self.entries.is_empty()
            && (self.entries.len() >= MAX_GPU_TEXTURES
                || self.total_bytes.saturating_add(byte_len) > MAX_GPU_TEXTURE_BYTES)
        {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(evicted) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.byte_len);
                canvas.delete_image(evicted.image_id);
            }
        }

        self.tick = self.tick.wrapping_add(1);
        self.total_bytes = self.total_bytes.saturating_add(byte_len);
        self.entries.insert(
            key,
            CachedGpuTexture {
                image_id,
                byte_len,
                last_used: self.tick,
            },
        );
    }

    fn clear(&mut self, canvas: &mut Canvas<OpenGl>) {
        for (_, entry) in self.entries.drain() {
            canvas.delete_image(entry.image_id);
        }
        self.total_bytes = 0;
    }
}

enum RenderGlContext {
    Headless(HeadlessEglContext),
    GbmKms(GbmKmsDisplaySurface),
}

impl RenderGlContext {
    fn make_current(&self) -> Result<(), SceneError> {
        match self {
            Self::Headless(egl) => egl.make_current(),
            Self::GbmKms(surf) => surf.make_current(),
        }
    }

    fn get_proc_address(&self, name: &CStr) -> *const c_void {
        match self {
            Self::Headless(egl) => egl.get_proc_address(name),
            Self::GbmKms(surf) => surf.get_proc_address(name),
        }
    }

    fn is_surfaceless(&self) -> bool {
        match self {
            Self::Headless(egl) => egl.is_surfaceless(),
            Self::GbmKms(_) => false,
        }
    }

    fn is_drm(&self) -> bool {
        matches!(self, Self::GbmKms(_))
    }

    fn drm_fd(&self) -> Option<i32> {
        match self {
            Self::Headless(_) => None,
            Self::GbmKms(surf) => {
                let fd = surf.drm_fd();
                (fd >= 0).then_some(fd)
            }
        }
    }

    fn present(&self) -> Result<(), SceneError> {
        match self {
            Self::Headless(_) => Ok(()),
            Self::GbmKms(surf) => surf.present(),
        }
    }
}

/// OpenGL ES 3.0 + `FemtoVG` renderer targeting an isolated `1920x1080` UI FBO,
/// backed by either a headless EGL context or a unified DRM/KMS GBM scanout surface.
///
/// Field drop order is significant: `canvas` and `ui_fbo` drop before `egl` so GL resources
/// are destroyed while the EGL context is still valid.
pub struct HeadlessRenderer {
    canvas: Canvas<OpenGl>,
    ui_fbo: UiFbo,
    regular_font: Option<FontId>,
    bold_font: Option<FontId>,
    image_cache: GpuImageCache,
    fallback_image_id: Option<ImageId>,
    readback_buf: Vec<u8>,
    egl: RenderGlContext,
}

impl HeadlessRenderer {
    /// Initializes a headless EGL 1.5 + GLES 3.0 `FemtoVG` renderer at `1920x1080`.
    pub fn new_1080p(scene: &SceneGraph) -> Result<Self, SceneError> {
        Self::new(TV_VIEWPORT_WIDTH, TV_VIEWPORT_HEIGHT, scene)
    }

    pub fn new(width: u32, height: u32, scene: &SceneGraph) -> Result<Self, SceneError> {
        let egl = RenderGlContext::Headless(HeadlessEglContext::new()?);
        Self::with_context(egl, width, height, scene)
    }

    /// Initializes a live DRM/KMS GBM + EGL 1.5 + GLES 3.0 `FemtoVG` renderer owning DRM master.
    pub fn new_drm(
        drm_device: impl AsRef<std::path::Path>,
        scene: &SceneGraph,
    ) -> Result<Self, SceneError> {
        let surface = GbmKmsDisplaySurface::open(drm_device)?;
        let width = surface.width().max(1);
        let height = surface.height().max(1);
        let egl = RenderGlContext::GbmKms(surface);
        Self::with_context(egl, width, height, scene)
    }

    fn with_context(
        egl: RenderGlContext,
        width: u32,
        height: u32,
        scene: &SceneGraph,
    ) -> Result<Self, SceneError> {
        egl.make_current()?;

        let gl =
            unsafe { glow::Context::from_loader_function_cstr(|name| egl.get_proc_address(name)) };
        let ui_fbo = UiFbo::new(gl, width, height)?;

        let mut renderer = unsafe {
            OpenGl::new_from_function_cstr(|name| egl.get_proc_address(name))
                .map_err(|e| SceneError::Renderer(format!("FemtoVG OpenGl init: {e:?}")))?
        };
        renderer.set_screen_target(Some(ui_fbo.fbo));

        let mut canvas = Canvas::new(renderer)
            .map_err(|e| SceneError::Renderer(format!("FemtoVG Canvas::new: {e:?}")))?;
        canvas.set_size(width, height, 1.0);

        let measurer = scene.text_measurer();
        let regular_font = measurer
            .regular_font_bytes()
            .and_then(|bytes| canvas.add_font_mem(bytes).ok());
        let bold_font = measurer
            .bold_font_bytes()
            .and_then(|bytes| canvas.add_font_mem(bytes).ok());

        let readback_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| SceneError::Renderer("FBO dimensions overflow".to_owned()))?;

        Ok(Self {
            canvas,
            ui_fbo,
            regular_font,
            bold_font,
            image_cache: GpuImageCache::default(),
            fallback_image_id: None,
            readback_buf: vec![0u8; readback_len],
            egl,
        })
    }

    pub fn is_surfaceless(&self) -> bool {
        self.egl.is_surfaceless()
    }

    pub fn is_drm(&self) -> bool {
        self.egl.is_drm()
    }

    pub fn drm_fd(&self) -> Option<i32> {
        self.egl.drm_fd()
    }

    pub fn make_current(&self) -> Result<(), SceneError> {
        self.egl.make_current()
    }

    pub fn get_proc_address(&self, name: &CStr) -> *const c_void {
        self.egl.get_proc_address(name)
    }

    /// Blits the UI FBO onto the default DRM/KMS GBM scanout framebuffer and flips the page.
    pub fn present_drm_frame(&mut self) -> Result<(), SceneError> {
        if !self.egl.is_drm() {
            return Ok(());
        }
        self.egl.make_current()?;
        let w = self.ui_fbo.width as i32;
        let h = self.ui_fbo.height as i32;
        unsafe {
            let gl = &self.ui_fbo.gl;
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.ui_fbo.fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::LINEAR);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        self.egl.present()
    }

    pub fn width(&self) -> u32 {
        self.ui_fbo.width
    }

    pub fn height(&self) -> u32 {
        self.ui_fbo.height
    }

    /// Returns the number of textures currently held in the bounded GPU image cache.
    pub fn cached_image_count(&self) -> usize {
        self.image_cache.entries.len()
    }

    /// Returns the total RGBA byte budget currently tracked by the bounded GPU image cache.
    pub fn cached_image_bytes(&self) -> usize {
        self.image_cache.total_bytes
    }

    /// Invalidates cached GPU textures (e.g. when the image store refreshes).
    pub fn clear_image_cache(&mut self) {
        self.image_cache.clear(&mut self.canvas);
        if let Some(fb_id) = self.fallback_image_id.take() {
            self.canvas.delete_image(fb_id);
        }
    }

    /// Renders the `SceneGraph` (plus optional virtual cursor overlay) into the `1920x1080` UI FBO.
    pub fn render_scene(
        &mut self,
        scene: &mut SceneGraph,
        image_provider: Option<&dyn ImageProvider>,
        now_ms: i64,
        include_cursor: bool,
    ) -> Result<(), SceneError> {
        self.egl.make_current()?;
        scene.prune_completed_transitions(now_ms);
        let boxes = scene.ensure_layout()?.clone();
        let cursor = scene.cursor_overlay();

        self.ui_fbo.bind();
        self.canvas
            .set_size(self.ui_fbo.width, self.ui_fbo.height, 1.0);
        self.canvas.reset();
        self.canvas.clear_rect(
            0,
            0,
            self.ui_fbo.width,
            self.ui_fbo.height,
            Color::rgba(0, 0, 0, 0),
        );

        self.paint_node(0, scene, &boxes, image_provider, now_ms, 1.0)?;

        if include_cursor
            && let Some(cursor_state) = cursor
            && cursor_state.visible
        {
            self.paint_cursor_overlay(cursor_state);
        }

        self.canvas.flush();
        Ok(())
    }

    /// Captures the `1920x1080` UI FBO pixels in top-down RGBA8888 order.
    pub fn read_fbo_rgba_top_down(&mut self) -> Result<Vec<u8>, SceneError> {
        self.egl.make_current()?;
        self.ui_fbo.read_rgba_bottom_up(&mut self.readback_buf);
        let w = self.ui_fbo.width as usize;
        let h = self.ui_fbo.height as usize;
        let stride = w * 4;
        let mut top_down = Vec::with_capacity(self.readback_buf.len());
        for y in (0..h).rev() {
            let start = y * stride;
            top_down.extend_from_slice(&self.readback_buf[start..start + stride]);
        }
        Ok(top_down)
    }

    /// Renders (or reads the current) UI FBO ONLY (never the video plane), downsamples to `640x360`,
    /// compresses via `libturbojpeg`, and wraps into a `tvos_protocol::PreviewFrame`.
    pub fn capture_preview_frame(
        &mut self,
        scene: &mut SceneGraph,
        image_provider: Option<&dyn ImageProvider>,
        now_ms: i64,
        drm_masked: bool,
        timestamp_ms: u32,
    ) -> Result<PreviewFrame, SceneError> {
        self.render_scene(scene, image_provider, now_ms, false)?;
        self.ui_fbo.read_rgba_bottom_up(&mut self.readback_buf);
        build_preview_frame_from_rgba(
            &self.readback_buf,
            self.ui_fbo.width,
            self.ui_fbo.height,
            true,
            drm_masked,
            timestamp_ms,
        )
    }

    /// Encodes a `640x360` UI-only `0x02` WebSocket binary preview packet.
    pub fn capture_preview_packet(
        &mut self,
        scene: &mut SceneGraph,
        image_provider: Option<&dyn ImageProvider>,
        now_ms: i64,
        drm_masked: bool,
        timestamp_ms: u32,
    ) -> Result<Vec<u8>, SceneError> {
        let frame =
            self.capture_preview_frame(scene, image_provider, now_ms, drm_masked, timestamp_ms)?;
        Ok(encode_preview_frame(&frame)?)
    }

    fn paint_node(
        &mut self,
        node_id: u64,
        scene: &SceneGraph,
        boxes: &HashMap<u64, LayoutBox>,
        image_provider: Option<&dyn ImageProvider>,
        now_ms: i64,
        parent_alpha: f32,
    ) -> Result<(), SceneError> {
        let Some(node) = scene.node(node_id) else {
            return Ok(());
        };
        let Some(&layout) = boxes.get(&node_id) else {
            return Ok(());
        };
        if !layout.visible {
            return Ok(());
        }

        let opacity = node_animated_value(
            &node.style,
            &node.transitions,
            AnimatedProperty::Opacity,
            now_ms,
        );
        let effective_alpha = (parent_alpha * opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        if effective_alpha <= 0.0 {
            return Ok(());
        }

        let scale = node_animated_value(
            &node.style,
            &node.transitions,
            AnimatedProperty::Scale,
            now_ms,
        );
        let tx = node_animated_value(
            &node.style,
            &node.transitions,
            AnimatedProperty::TranslateX,
            now_ms,
        );
        let ty = node_animated_value(
            &node.style,
            &node.transitions,
            AnimatedProperty::TranslateY,
            now_ms,
        );

        let style = &node.style;
        let radius = style.view.border_radius.unwrap_or(0.0).max(0.0);

        self.canvas.save();
        self.canvas.set_global_alpha(effective_alpha);

        if tx != 0.0 || ty != 0.0 || (scale - 1.0).abs() > f32::EPSILON {
            let cx = layout.x + layout.width * 0.5;
            let cy = layout.y + layout.height * 0.5;
            self.canvas.translate(cx + tx, cy + ty);
            self.canvas.scale(scale, scale);
            self.canvas.translate(-cx, -cy);
        }

        if let Some(bg) = style.view.background_color
            && (bg & 0xff) > 0
            && layout.width > 0.0
            && layout.height > 0.0
        {
            let path = build_rect_path(layout.x, layout.y, layout.width, layout.height, radius);
            let paint = Paint::color(rgba_u32_to_color(bg));
            self.canvas.fill_path(&path, &paint);
        }

        if style.view.overflow.as_deref() == Some("hidden") {
            if radius > 0.0 {
                self.canvas.intersect_rounded_scissor(
                    layout.x,
                    layout.y,
                    layout.width,
                    layout.height,
                    radius,
                );
            } else {
                self.canvas
                    .intersect_scissor(layout.x, layout.y, layout.width, layout.height);
            }
        }

        match node.node_type {
            NodeType::Image => {
                if layout.width > 0.0 && layout.height > 0.0 {
                    self.paint_image_node(node, layout, radius, image_provider)?;
                }
            }
            NodeType::Text => {
                if !node.text.is_empty() && layout.width > 0.0 && layout.height > 0.0 {
                    self.paint_text_node(node, layout, scene);
                }
            }
            NodeType::Root | NodeType::View => {}
        }

        for &child_id in &node.children {
            self.paint_node(child_id, scene, boxes, image_provider, now_ms, effective_alpha)?;
        }

        if let (Some(bw), Some(bc)) = (style.view.border_width, style.view.border_color)
            && bw > 0.0
            && (bc & 0xff) > 0
            && layout.width > 0.0
            && layout.height > 0.0
        {
            let inset = bw * 0.5;
            let path = build_rect_path(
                layout.x + inset,
                layout.y + inset,
                (layout.width - bw).max(0.0),
                (layout.height - bw).max(0.0),
                (radius - inset).max(0.0),
            );
            let mut paint = Paint::color(rgba_u32_to_color(bc));
            paint.set_line_width(bw);
            self.canvas.stroke_path(&path, &paint);
        }

        self.canvas.restore();
        Ok(())
    }

    fn paint_image_node(
        &mut self,
        node: &SceneNode,
        layout: LayoutBox,
        radius: f32,
        image_provider: Option<&dyn ImageProvider>,
    ) -> Result<(), SceneError> {
        let img_id = self.resolve_or_create_image(&node.src, image_provider)?;
        let path = build_rect_path(layout.x, layout.y, layout.width, layout.height, radius);
        let paint = Paint::image(
            img_id,
            layout.x,
            layout.y,
            layout.width,
            layout.height,
            0.0,
            1.0,
        );
        self.canvas.fill_path(&path, &paint);
        Ok(())
    }

    fn resolve_or_create_image(
        &mut self,
        src: &str,
        image_provider: Option<&dyn ImageProvider>,
    ) -> Result<ImageId, SceneError> {
        if src.starts_with("cache://") {
            if let Some(cached_id) = self.image_cache.get_touch(src) {
                return Ok(cached_id);
            }

            if let Some(provider) = image_provider
                && let Some((pw, ph, data)) = provider.get_rgba(src)
                && pw > 0
                && ph > 0
                && data.len() == (pw as usize) * (ph as usize) * 4
            {
                let byte_len = data.len();
                let pixels: Vec<RGBA8> = data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| RGBA8::new(c[0], c[1], c[2], c[3]))
                    .collect();

                let img_id = self
                    .canvas
                    .create_image(ImgRef::new(&pixels, pw as usize, ph as usize), ImageFlags::empty())
                    .map_err(|e| SceneError::Renderer(format!("create_image: {e:?}")))?;
                self.image_cache
                    .insert(src.to_owned(), img_id, byte_len, &mut self.canvas);
                return Ok(img_id);
            }

            // Never cache fallback plates under `cache://...` keys so late RamStore updates
            // render immediately on the next frame.
            return self.get_or_create_fallback_image();
        }

        self.get_or_create_fallback_image()
    }

    fn get_or_create_fallback_image(&mut self) -> Result<ImageId, SceneError> {
        if let Some(id) = self.fallback_image_id {
            return Ok(id);
        }
        let (w, h, rgba) = generate_procedural_plate("fallback", 160, 90);
        let pixels: Vec<RGBA8> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| RGBA8::new(c[0], c[1], c[2], c[3]))
            .collect();
        let img_id = self
            .canvas
            .create_image(ImgRef::new(&pixels, w, h), ImageFlags::empty())
            .map_err(|e| SceneError::Renderer(format!("create_fallback_image: {e:?}")))?;
        self.fallback_image_id = Some(img_id);
        Ok(img_id)
    }

    fn paint_text_node(&mut self, node: &SceneNode, layout: LayoutBox, scene: &SceneGraph) {
        let (pad_h, pad_v) = extract_padding(&node.style);
        let inner_x = layout.x + pad_h;
        let inner_y = layout.y + pad_v;
        let inner_w = (layout.width - pad_h * 2.0).max(0.0);

        let font_size = node.style.font_size.unwrap_or(24.0);
        let font_weight = node.style.font_weight.unwrap_or(400);
        let line_height = compute_line_height(font_size);

        let lines = layout_text_lines(
            &node.text,
            inner_w,
            node.max_lines,
            font_size,
            font_weight,
            scene.text_measurer(),
        );

        let color = node.style.color.unwrap_or(0xF2F3_F5FF);
        let mut paint = Paint::color(rgba_u32_to_color(color));
        paint.set_font_size(font_size);
        paint.set_text_baseline(Baseline::Top);

        let font_id = if font_weight >= 600 {
            self.bold_font.or(self.regular_font)
        } else {
            self.regular_font
        };
        if let Some(fid) = font_id {
            paint.set_font(&[fid]);
        } else {
            return;
        }

        let (align, draw_x) = match node.style.text_align.as_deref() {
            Some("center") => (Align::Center, inner_x + inner_w * 0.5),
            Some("right") => (Align::Right, inner_x + inner_w),
            _ => (Align::Left, inner_x),
        };
        paint.set_text_align(align);

        for (i, line) in lines.iter().enumerate() {
            let y = inner_y + (i as f32) * line_height;
            let _ = self.canvas.fill_text(draw_x, y, line, &paint);
        }
    }

    fn paint_cursor_overlay(&mut self, cursor: CursorOverlayState) {
        self.canvas.save();
        let mut path = Path::new();
        let r = if cursor.pressed { 14.0 } else { 11.0 };
        path.circle(cursor.x, cursor.y, r);
        let fill_color = if cursor.pressed {
            Color::rgba(0, 210, 198, 115)
        } else {
            Color::rgba(255, 255, 255, 90)
        };
        self.canvas.fill_path(&path, &Paint::color(fill_color));
        let mut stroke = Paint::color(Color::rgba(255, 255, 255, 255));
        stroke.set_line_width(2.5);
        self.canvas.stroke_path(&path, &stroke);
        self.canvas.restore();
    }
}

fn rgba_u32_to_color(rgba: u32) -> Color {
    let r = ((rgba >> 24) & 0xff) as u8;
    let g = ((rgba >> 16) & 0xff) as u8;
    let b = ((rgba >> 8) & 0xff) as u8;
    let a = (rgba & 0xff) as u8;
    Color::rgba(r, g, b, a)
}

fn build_rect_path(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Path {
    let mut path = Path::new();
    let r = radius.min(width * 0.5).min(height * 0.5).max(0.0);
    if r > 0.0 {
        path.rounded_rect(x, y, width, height, r);
    } else {
        path.rect(x, y, width, height);
    }
    path
}

/// Deterministic RGBA8888 procedural plate used when a `cache://` image is not yet populated.
fn generate_procedural_plate(src: &str, width: usize, height: usize) -> (usize, usize, Vec<u8>) {
    // Same FNV-1a palette seeds as `tvos_protocol::cache_uri`
    const PLATES: &[[[u8; 3]; 3]] = &[
        [[0x15, 0x22, 0x38], [0x0B, 0x13, 0x20], [0x00, 0xD2, 0xC6]],
        [[0x23, 0x19, 0x42], [0x12, 0x0D, 0x24], [0xFF, 0xC8, 0x57]],
        [[0x1B, 0x2A, 0x4A], [0x0E, 0x17, 0x2B], [0x38, 0xBD, 0xF8]],
        [[0x2D, 0x1B, 0x2E], [0x16, 0x0D, 0x17], [0xFB, 0x71, 0x85]],
        [[0x14, 0x2B, 0x27], [0x0A, 0x17, 0x15], [0x34, 0xD3, 0x99]],
        [[0x2B, 0x21, 0x18], [0x17, 0x11, 0x0C], [0xF5, 0x9E, 0x0B]],
    ];

    let mut hash: u32 = 2_166_136_261;
    for b in src.as_bytes() {
        hash ^= u32::from(*b);
        hash = hash.wrapping_mul(16_777_619);
    }
    let palette = &PLATES[(hash as usize) % PLATES.len()];
    let c1 = palette[0];
    let c2 = palette[1];
    let accent = palette[2];

    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let ty = y as f32 / height.max(1) as f32;
        for x in 0..width {
            let tx = x as f32 / width.max(1) as f32;
            let t = (tx * 0.6 + ty * 0.4).clamp(0.0, 1.0);
            let is_accent_bar = y >= height.saturating_sub(14)
                && y <= height.saturating_sub(10)
                && (12..=56).contains(&x);
            if is_accent_bar {
                rgba.extend_from_slice(&[accent[0], accent[1], accent[2], 255]);
            } else {
                let r = (f32::from(c1[0]) * (1.0 - t) + f32::from(c2[0]) * t) as u8;
                let g = (f32::from(c1[1]) * (1.0 - t) + f32::from(c2[1]) * t) as u8;
                let b = (f32::from(c1[2]) * (1.0 - t) + f32::from(c2[2]) * t) as u8;
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
    }
    (width, height, rgba)
}

//! HDMI display output implementation over the `hal-drm-egl` DI port.
//!
//! Law 3: `display-hdmi` depends exclusively on `hal-drm-egl` rather than raw
//! DRM/GBM/EGL bindings.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use bytes::Bytes;
use contracts::common::RectU32;
use contracts::display::{
    ColorRgba, DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame,
    ViewportSpec,
};
use display::{
    check_surface_epoch, rect_clamp_to_viewport, CompositorMode, DisplayOutput, VideoInteropToken,
    VideoRenderBridge, VideoRenderTarget,
};
use hal_drm_egl::{DrmDisplayBackend, DrmError, GlesApi, GL_ALPHA, GL_RGBA, GL_UNPACK_ALIGNMENT};

/// Default GPU LRU texture cache budget (`64 MiB`).
pub const GPU_TEXTURE_CACHE_BUDGET_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
struct CachedTexture {
    id: u32,
    format: TextureFormat,
    bytes: usize,
    last_used: u64,
}

#[derive(Default)]
struct CompositorState {
    textures: HashMap<TextureKey, CachedTexture>,
    used_bytes: usize,
    clock: u64,
    pending_frame: Option<UiFrame>,
}

impl CompositorState {
    fn next_tick(&mut self) -> u64 {
        self.clock = self.clock.saturating_add(1);
        self.clock
    }

    fn touch(&mut self, key: &TextureKey) -> Option<CachedTexture> {
        let tick = self.next_tick();
        let entry = self.textures.get_mut(key)?;
        entry.last_used = tick;
        Some(*entry)
    }

    fn insert_and_evict(&mut self, key: TextureKey, entry: CachedTexture, max_bytes: usize) -> Vec<u32> {
        let mut deleted = Vec::new();
        if let Some(prev) = self.textures.insert(key.clone(), entry) {
            self.used_bytes = self.used_bytes.saturating_sub(prev.bytes);
            deleted.push(prev.id);
        }
        self.used_bytes = self.used_bytes.saturating_add(entry.bytes);
        while self.used_bytes > max_bytes {
            let victim = self
                .textures
                .iter()
                .filter(|(k, _)| **k != key && matches!(k, TextureKey::Asset { .. }))
                .min_by_key(|(_, v)| v.last_used)
                .or_else(|| self.textures.iter().filter(|(k, _)| **k != key).min_by_key(|(_, v)| v.last_used))
                .map(|(k, _)| k.clone());
            let Some(victim_key) = victim else { break };
            if let Some(removed) = self.textures.remove(&victim_key) {
                self.used_bytes = self.used_bytes.saturating_sub(removed.bytes);
                deleted.push(removed.id);
            }
        }
        deleted
    }

    fn clear_all(&mut self) -> Vec<u32> {
        self.used_bytes = 0;
        self.pending_frame = None;
        self.textures.drain().map(|(_, v)| v.id).collect()
    }
}

/// [`DisplayOutput`] and [`DisplaySurfacePort`] implementation over injected
/// [`DrmDisplayBackend`], optional [`GlesApi`], and optional [`VideoRenderBridge`].
pub struct HdmiDisplayOutput {
    backend: Arc<dyn DrmDisplayBackend>,
    gles: Option<Arc<dyn GlesApi>>,
    video_bridge: Option<Arc<dyn VideoRenderBridge>>,
    max_cache_bytes: usize,
    state: Mutex<CompositorState>,
}

impl HdmiDisplayOutput {
    /// Constructs an `HdmiDisplayOutput` from an injected [`DrmDisplayBackend`].
    pub fn new(backend: Arc<dyn DrmDisplayBackend>) -> Self {
        Self {
            backend,
            gles: None,
            video_bridge: None,
            max_cache_bytes: GPU_TEXTURE_CACHE_BUDGET_BYTES,
            state: Mutex::new(CompositorState::default()),
        }
    }

    /// Constructs a compositing `HdmiDisplayOutput` with the default `64 MiB` cache budget.
    pub fn with_compositor(
        backend: Arc<dyn DrmDisplayBackend>,
        gles: Arc<dyn GlesApi>,
        video_bridge: Option<Arc<dyn VideoRenderBridge>>,
    ) -> Self {
        Self::with_compositor_and_budget(backend, gles, video_bridge, GPU_TEXTURE_CACHE_BUDGET_BYTES)
    }

    /// Constructs a compositing `HdmiDisplayOutput` with an explicit cache budget in bytes.
    pub fn with_compositor_and_budget(
        backend: Arc<dyn DrmDisplayBackend>,
        gles: Arc<dyn GlesApi>,
        video_bridge: Option<Arc<dyn VideoRenderBridge>>,
        max_cache_bytes: usize,
    ) -> Self {
        Self {
            backend,
            gles: Some(gles),
            video_bridge,
            max_cache_bytes,
            state: Mutex::new(CompositorState::default()),
        }
    }

    /// Returns the configured GPU texture cache byte budget.
    pub fn cache_budget_bytes(&self) -> usize {
        self.max_cache_bytes
    }

    /// Returns the bytes currently occupied by cached GPU textures.
    pub fn cache_used_bytes(&self) -> usize {
        lock_unpoisoned(&self.state).used_bytes
    }

    /// Returns `true` if `key` is currently resident in the GPU texture cache.
    pub fn contains_texture(&self, key: &TextureKey) -> bool {
        lock_unpoisoned(&self.state).textures.contains_key(key)
    }

    fn delete_textures(&self, ids: Vec<u32>) {
        if let Some(gl) = &self.gles {
            for id in ids {
                gl.delete_texture(id);
            }
        }
    }

    fn render_pending_ui_frame(&self, gl: &dyn GlesApi) -> Result<(), SurfaceError> {
        let Some(frame) = lock_unpoisoned(&self.state).pending_frame.clone() else {
            return Ok(());
        };
        let mut clip_stack: Vec<RectU32> = Vec::new();
        for op in &frame.ops {
            match op {
                DrawOp::Rect { dst, color, radius } => {
                    gl.use_program("rect_sdf");
                    gl.set_uniform_f32("u_radius", *radius);
                    gl.draw_quad("rect", *dst, *color);
                }
                DrawOp::LinearGradient { dst, start, end, angle_deg } => {
                    gl.use_program("linear_gradient");
                    gl.set_uniform_vec4("u_start_color", color_to_vec4(*start));
                    gl.set_uniform_vec4("u_end_color", color_to_vec4(*end));
                    gl.set_uniform_f32("u_angle_deg", *angle_deg);
                    gl.draw_quad("linear_gradient", *dst, *start);
                }
                DrawOp::ShadowQuad { dst, color, spread, radius } => {
                    gl.use_program("shadow_quad");
                    gl.set_uniform_f32("u_spread", *spread);
                    gl.set_uniform_f32("u_radius", *radius);
                    gl.draw_quad("shadow_quad", *dst, *color);
                }
                DrawOp::TexturedQuad { key, src_uv, dst, tint } => {
                    let entry = lock_unpoisoned(&self.state)
                        .touch(key)
                        .ok_or_else(|| SurfaceError::UploadFailed {
                            message: format!("texture key not uploaded: {key:?}"),
                        })?;
                    gl.use_program("textured_quad");
                    gl.bind_texture(entry.id);
                    gl.set_uniform_vec4("u_src_uv", [src_uv.u0, src_uv.v0, src_uv.u1, src_uv.v1]);
                    gl.set_uniform_f32("u_is_alpha8", if entry.format == TextureFormat::Alpha8 { 1.0 } else { 0.0 });
                    gl.draw_quad("textured_quad", *dst, *tint);
                }
                DrawOp::PushClip { rect } => {
                    let active = match clip_stack.last().copied() {
                        Some(parent) => intersect_rect(parent, *rect),
                        None => {
                            gl.enable_scissor(true);
                            *rect
                        }
                    };
                    gl.set_scissor(active.x as i32, active.y as i32, active.width as i32, active.height as i32);
                    clip_stack.push(active);
                }
                DrawOp::PopClip => {
                    clip_stack.pop();
                    if let Some(parent) = clip_stack.last().copied() {
                        gl.set_scissor(parent.x as i32, parent.y as i32, parent.width as i32, parent.height as i32);
                    } else {
                        gl.enable_scissor(false);
                    }
                }
            }
        }
        Ok(())
    }
}

impl DisplaySurfacePort for HdmiDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        self.backend.viewport()
    }

    fn upload_texture(
        &self,
        epoch: u64,
        key: TextureKey,
        w: u32,
        h: u32,
        fmt: TextureFormat,
        bytes: Bytes,
    ) -> Result<(), SurfaceError> {
        check_surface_epoch(self.backend.viewport().surface_epoch, epoch)?;
        let (gl_format, alignment, bpp) = match fmt {
            TextureFormat::Alpha8 => (GL_ALPHA, 1i32, 1usize),
            TextureFormat::Rgba8 => (GL_RGBA, 4i32, 4usize),
        };
        let expected_len = (w as usize)
            .checked_mul(h as usize)
            .and_then(|px| px.checked_mul(bpp))
            .ok_or_else(|| upload_msg(format!("texture dimensions overflow: {w}x{h}")))?;
        if w == 0 || h == 0 || bytes.len() != expected_len {
            return Err(upload_msg(format!(
                "invalid texture payload for {w}x{h} {fmt:?}: expected {expected_len} bytes, got {}",
                bytes.len()
            )));
        }
        if expected_len > self.max_cache_bytes {
            return Err(upload_msg(format!(
                "texture of {expected_len} bytes exceeds cache budget of {} bytes",
                self.max_cache_bytes
            )));
        }
        let gl = self.gles.as_ref().ok_or_else(|| upload_msg("no GLES backend configured".into()))?;
        let texture_id = gl.gen_texture().map_err(drm_upload_err)?;
        gl.bind_texture(texture_id);
        gl.pixel_storei(GL_UNPACK_ALIGNMENT, alignment);
        if let Err(err) = gl.tex_image_2d(w, h, gl_format, &bytes) {
            gl.delete_texture(texture_id);
            return Err(drm_upload_err(err));
        }
        let deleted = {
            let mut state = lock_unpoisoned(&self.state);
            let tick = state.next_tick();
            state.insert_and_evict(
                key,
                CachedTexture { id: texture_id, format: fmt, bytes: expected_len, last_used: tick },
                self.max_cache_bytes,
            )
        };
        self.delete_textures(deleted);
        Ok(())
    }

    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError> {
        check_surface_epoch(self.backend.viewport().surface_epoch, frame.surface_epoch)?;
        lock_unpoisoned(&self.state).pending_frame = Some(frame);
        Ok(())
    }
}

impl DisplayOutput for HdmiDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        self.backend.viewport()
    }

    fn present_frame(
        &self,
        epoch: u64,
        mode: CompositorMode,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        let vp = self.backend.viewport();
        check_surface_epoch(vp.surface_epoch, epoch)?;
        if let Some(token) = interop {
            if !token.is_valid_for_epoch(vp.surface_epoch) {
                return Err(SurfaceError::ContextReset { new_epoch: vp.surface_epoch });
            }
        }
        let bounds = RectU32 { x: 0, y: 0, width: vp.width, height: vp.height };
        for &rect in dirty_rects {
            let _clamped = rect_clamp_to_viewport(rect, bounds);
        }
        if matches!(mode, CompositorMode::VideoOnly | CompositorMode::VideoWithOsd) {
            if let Some(bridge) = &self.video_bridge {
                bridge.render_video(VideoRenderTarget::GlFbo { fbo: 0, width: vp.width, height: vp.height })?;
            }
        }
        if matches!(mode, CompositorMode::UiOnly | CompositorMode::VideoWithOsd) {
            if let Some(gl) = &self.gles {
                self.render_pending_ui_frame(gl.as_ref())?;
            }
        }
        self.backend.swap_buffers(epoch)
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        let deleted = lock_unpoisoned(&self.state).clear_all();
        self.delete_textures(deleted);
        let mut vp = self.backend.viewport();
        while vp.surface_epoch < new_epoch {
            let next = self.backend.trigger_hotplug(vp.width, vp.height);
            if next.surface_epoch <= vp.surface_epoch {
                break;
            }
            vp = next;
        }
        vp
    }
}

impl Drop for HdmiDisplayOutput {
    fn drop(&mut self) {
        let deleted = lock_unpoisoned(&self.state).clear_all();
        self.delete_textures(deleted);
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

fn color_to_vec4(c: ColorRgba) -> [f32; 4] {
    [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0, c.a as f32 / 255.0]
}

fn upload_msg(message: String) -> SurfaceError {
    SurfaceError::UploadFailed { message }
}

fn drm_upload_err(err: DrmError) -> SurfaceError {
    upload_msg(err.to_string())
}

fn intersect_rect(a: RectU32, b: RectU32) -> RectU32 {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.x.saturating_add(a.width).min(b.x.saturating_add(b.width));
    let y1 = a.y.saturating_add(a.height).min(b.y.saturating_add(b.height));
    RectU32 { x: x0, y: y0, width: x1.saturating_sub(x0), height: y1.saturating_sub(y0) }
}

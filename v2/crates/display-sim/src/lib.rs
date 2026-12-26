//! Offline headless RGBA8 display simulator implementing [`display::DisplayOutput`]
//! and [`contracts::display::DisplaySurfacePort`].

use std::collections::HashMap;
use std::sync::Mutex;

use bytes::Bytes;
use contracts::common::RectU32;
use contracts::display::{
    ColorRgba, DisplaySurfacePort, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame,
    UvRect, ViewportSpec,
};
use display::{
    check_surface_epoch, rect_clamp_to_viewport, CompositorMode, DisplayOutput, VideoInteropToken,
};

/// Default headless simulator viewport width (`1280`).
pub const DEFAULT_WIDTH: u32 = 1280;
/// Default headless simulator viewport height (`720`).
pub const DEFAULT_HEIGHT: u32 = 720;

struct CachedTexture {
    width: u32,
    height: u32,
    format: TextureFormat,
    bytes: Bytes,
}

struct SimState {
    width: u32,
    height: u32,
    surface_epoch: u64,
    pixels: Vec<u8>,
    textures: HashMap<TextureKey, CachedTexture>,
    presented_frames: usize,
}

impl SimState {
    fn viewport_rect(&self) -> RectU32 {
        RectU32 {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
        }
    }

    fn viewport_spec(&self) -> ViewportSpec {
        ViewportSpec {
            width: self.width,
            height: self.height,
            surface_epoch: self.surface_epoch,
        }
    }

    fn pixel_offset(&self, x: u32, y: u32) -> Option<usize> {
        pixel_offset(self.width, self.height, x, y)
    }

    fn blend_pixel(&mut self, x: u32, y: u32, src: ColorRgba) {
        blend_pixel_buf(&mut self.pixels, self.width, self.height, x, y, src);
    }

    fn fill_rect(&mut self, rect: RectU32, clip: RectU32, color: ColorRgba) {
        let bounded = rect_clamp_to_viewport(rect, clip);
        if bounded.width == 0 || bounded.height == 0 {
            return;
        }
        let y_end = bounded.y.saturating_add(bounded.height);
        let x_end = bounded.x.saturating_add(bounded.width);
        for y in bounded.y..y_end {
            for x in bounded.x..x_end {
                self.blend_pixel(x, y, color);
            }
        }
    }

    fn fill_rounded_rect(&mut self, dst: RectU32, clip: RectU32, color: ColorRgba, radius: f32) {
        let bounded = rect_clamp_to_viewport(dst, clip);
        if bounded.width == 0 || bounded.height == 0 {
            return;
        }
        let y_end = bounded.y.saturating_add(bounded.height);
        let x_end = bounded.x.saturating_add(bounded.width);
        for y in bounded.y..y_end {
            let py = y as f32 + 0.5;
            for x in bounded.x..x_end {
                let px = x as f32 + 0.5;
                let dist = rounded_rect_sdf(px, py, dst, radius);
                let coverage = (0.5 - dist).clamp(0.0, 1.0);
                if coverage <= 0.0 {
                    continue;
                }
                let src = scale_alpha(color, coverage);
                self.blend_pixel(x, y, src);
            }
        }
    }

    fn fill_shadow_quad(
        &mut self,
        dst: RectU32,
        clip: RectU32,
        color: ColorRgba,
        spread: f32,
        radius: f32,
    ) {
        let bounded = rect_clamp_to_viewport(dst, clip);
        if bounded.width == 0 || bounded.height == 0 {
            return;
        }
        let falloff = spread.max(1.0);
        let y_end = bounded.y.saturating_add(bounded.height);
        let x_end = bounded.x.saturating_add(bounded.width);
        for y in bounded.y..y_end {
            let py = y as f32 + 0.5;
            for x in bounded.x..x_end {
                let px = x as f32 + 0.5;
                let dist = rounded_rect_sdf(px, py, dst, radius);
                if dist >= 0.0 {
                    continue;
                }
                let coverage = ((-dist) / falloff).clamp(0.0, 1.0);
                if coverage <= 0.0 {
                    continue;
                }
                let src = scale_alpha(color, coverage);
                self.blend_pixel(x, y, src);
            }
        }
    }

    fn fill_textured_quad(
        &mut self,
        key: &TextureKey,
        src_uv: UvRect,
        dst: RectU32,
        clip: RectU32,
        tint: ColorRgba,
    ) {
        let bounded = rect_clamp_to_viewport(dst, clip);
        if bounded.width == 0 || bounded.height == 0 {
            return;
        }
        let Some(tex) = self.textures.get(key) else {
            self.fill_rect(dst, clip, tint);
            return;
        };

        let dst_w = dst.width.max(1) as f32;
        let dst_h = dst.height.max(1) as f32;
        let tex_w = tex.width;
        let tex_h = tex.height;
        let y_end = bounded.y.saturating_add(bounded.height);
        let x_end = bounded.x.saturating_add(bounded.width);

        for y in bounded.y..y_end {
            let ny = (y - dst.y) as f32 / dst_h;
            let v = (src_uv.v0 + (src_uv.v1 - src_uv.v0) * ny).clamp(0.0, 1.0);
            let ty = ((v * tex_h as f32) as u32).min(tex_h - 1);
            for x in bounded.x..x_end {
                let nx = (x - dst.x) as f32 / dst_w;
                let u = (src_uv.u0 + (src_uv.u1 - src_uv.u0) * nx).clamp(0.0, 1.0);
                let tx = ((u * tex_w as f32) as u32).min(tex_w - 1);
                let src = sample_texel(tex, tx, ty, tint);
                blend_pixel_buf(&mut self.pixels, self.width, self.height, x, y, src);
            }
        }
    }

    fn fill_linear_gradient(
        &mut self,
        dst: RectU32,
        clip: RectU32,
        start: ColorRgba,
        end: ColorRgba,
        angle_deg: f32,
    ) {
        let bounded = rect_clamp_to_viewport(dst, clip);
        if bounded.width == 0 || bounded.height == 0 {
            return;
        }
        let rad = angle_deg.to_radians();
        let dir_x = rad.cos();
        let dir_y = rad.sin();
        let span = dir_x.abs() + dir_y.abs();
        let w_denom = dst.width.saturating_sub(1) as f32;
        let h_denom = dst.height.saturating_sub(1) as f32;

        let y_end = bounded.y.saturating_add(bounded.height);
        let x_end = bounded.x.saturating_add(bounded.width);
        for y in bounded.y..y_end {
            let ny = if dst.height > 1 {
                (y - dst.y) as f32 / h_denom
            } else {
                0.0
            };
            for x in bounded.x..x_end {
                let nx = if dst.width > 1 {
                    (x - dst.x) as f32 / w_denom
                } else {
                    0.0
                };
                let t = if span > f32::EPSILON {
                    let centered = (nx - 0.5) * dir_x + (ny - 0.5) * dir_y;
                    (centered / span + 0.5).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let color = lerp_rgba(start, end, t);
                self.blend_pixel(x, y, color);
            }
        }
    }
}

fn pixel_offset(width: u32, height: u32, x: u32, y: u32) -> Option<usize> {
    if x >= width || y >= height {
        return None;
    }
    let idx = (y as usize)
        .checked_mul(width as usize)?
        .checked_add(x as usize)?;
    idx.checked_mul(4)
}

fn blend_pixel_buf(pixels: &mut [u8], width: u32, height: u32, x: u32, y: u32, src: ColorRgba) {
    let Some(offset) = pixel_offset(width, height, x, y) else {
        return;
    };
    if src.a == 255 {
        pixels[offset] = src.r;
        pixels[offset + 1] = src.g;
        pixels[offset + 2] = src.b;
        pixels[offset + 3] = 255;
        return;
    }
    if src.a == 0 {
        return;
    }
    let sa = src.a as f32 / 255.0;
    let inv_sa = 1.0 - sa;
    let dst_r = pixels[offset] as f32;
    let dst_g = pixels[offset + 1] as f32;
    let dst_b = pixels[offset + 2] as f32;
    let dst_a = pixels[offset + 3] as f32 / 255.0;

    let out_a = sa + dst_a * inv_sa;
    if out_a <= f32::EPSILON {
        pixels[offset..offset + 4].fill(0);
        return;
    }
    pixels[offset] = ((src.r as f32 * sa + dst_r * dst_a * inv_sa) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    pixels[offset + 1] = ((src.g as f32 * sa + dst_g * dst_a * inv_sa) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    pixels[offset + 2] = ((src.b as f32 * sa + dst_b * dst_a * inv_sa) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    pixels[offset + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn rounded_rect_sdf(px: f32, py: f32, dst: RectU32, radius: f32) -> f32 {
    let half_w = dst.width as f32 * 0.5;
    let half_h = dst.height as f32 * 0.5;
    let r = radius.clamp(0.0, half_w.min(half_h));
    let cx = dst.x as f32 + half_w;
    let cy = dst.y as f32 + half_h;
    let qx = (px - cx).abs() - (half_w - r);
    let qy = (py - cy).abs() - (half_h - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn scale_alpha(color: ColorRgba, coverage: f32) -> ColorRgba {
    ColorRgba {
        r: color.r,
        g: color.g,
        b: color.b,
        a: (color.a as f32 * coverage).round().clamp(0.0, 255.0) as u8,
    }
}

fn mul_u8(a: u8, b: u8) -> u8 {
    ((a as u16 * b as u16 + 127) / 255) as u8
}

fn sample_texel(tex: &CachedTexture, tx: u32, ty: u32, tint: ColorRgba) -> ColorRgba {
    let idx = (ty as usize) * (tex.width as usize) + (tx as usize);
    match tex.format {
        TextureFormat::Alpha8 => ColorRgba {
            r: tint.r,
            g: tint.g,
            b: tint.b,
            a: mul_u8(tint.a, tex.bytes[idx]),
        },
        TextureFormat::Rgba8 => {
            let off = idx * 4;
            ColorRgba {
                r: mul_u8(tex.bytes[off], tint.r),
                g: mul_u8(tex.bytes[off + 1], tint.g),
                b: mul_u8(tex.bytes[off + 2], tint.b),
                a: mul_u8(tex.bytes[off + 3], tint.a),
            }
        }
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let af = a as f32;
    let bf = b as f32;
    (af + (bf - af) * t).round().clamp(0.0, 255.0) as u8
}

fn lerp_rgba(start: ColorRgba, end: ColorRgba, t: f32) -> ColorRgba {
    ColorRgba {
        r: lerp_u8(start.r, end.r, t),
        g: lerp_u8(start.g, end.g, t),
        b: lerp_u8(start.b, end.b, t),
        a: lerp_u8(start.a, end.a, t),
    }
}

/// Offline headless [`DisplayOutput`] and [`DisplaySurfacePort`] simulator backed by an RGBA8 framebuffer.
pub struct SimDisplayOutput {
    state: Mutex<SimState>,
}

impl SimDisplayOutput {
    /// Creates a simulator with default dimensions (`1280x720`) and `surface_epoch = 0`.
    pub fn new() -> Self {
        Self::with_dimensions(DEFAULT_WIDTH, DEFAULT_HEIGHT)
    }

    /// Creates a simulator with explicit pixel dimensions and `surface_epoch = 0`.
    pub fn with_dimensions(width: u32, height: u32) -> Self {
        let len = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        Self {
            state: Mutex::new(SimState {
                width,
                height,
                surface_epoch: 0,
                pixels: vec![0u8; len],
                textures: HashMap::new(),
                presented_frames: 0,
            }),
        }
    }

    /// Returns the current framebuffer width in pixels.
    pub fn width(&self) -> u32 {
        self.lock_state().width
    }

    /// Returns the current framebuffer height in pixels.
    pub fn height(&self) -> u32 {
        self.lock_state().height
    }

    /// Fills the entire RGBA framebuffer with `color`.
    pub fn clear(&self, color: ColorRgba) {
        let mut state = self.lock_state();
        for px in state.pixels.chunks_exact_mut(4) {
            px[0] = color.r;
            px[1] = color.g;
            px[2] = color.b;
            px[3] = color.a;
        }
    }

    /// Renders all [`DrawOp`]s in `frame` into the RGBA framebuffer.
    pub fn render_frame(&self, frame: &UiFrame) -> Result<(), SurfaceError> {
        let mut state = self.lock_state();
        check_surface_epoch(state.surface_epoch, frame.surface_epoch)?;

        let root_clip = state.viewport_rect();
        let mut clip_stack = vec![root_clip];

        for op in &frame.ops {
            let active_clip = clip_stack.last().copied().unwrap_or(root_clip);
            match op {
                DrawOp::Rect { dst, color, radius } => {
                    if *radius > 0.0 {
                        state.fill_rounded_rect(*dst, active_clip, *color, *radius);
                    } else {
                        state.fill_rect(*dst, active_clip, *color);
                    }
                }
                DrawOp::LinearGradient {
                    dst,
                    start,
                    end,
                    angle_deg,
                } => {
                    state.fill_linear_gradient(*dst, active_clip, *start, *end, *angle_deg);
                }
                DrawOp::ShadowQuad {
                    dst,
                    color,
                    spread,
                    radius,
                } => {
                    state.fill_shadow_quad(*dst, active_clip, *color, *spread, *radius);
                }
                DrawOp::TexturedQuad {
                    key,
                    src_uv,
                    dst,
                    tint,
                } => {
                    state.fill_textured_quad(key, *src_uv, *dst, active_clip, *tint);
                }
                DrawOp::PushClip { rect } => {
                    let clipped = rect_clamp_to_viewport(*rect, active_clip);
                    clip_stack.push(clipped);
                }
                DrawOp::PopClip => {
                    if clip_stack.len() > 1 {
                        clip_stack.pop();
                    }
                }
            }
        }

        Ok(())
    }

    /// Returns a snapshot copy of the RGBA8 framebuffer (`width * height * 4` bytes, row-major).
    pub fn pixels(&self) -> Vec<u8> {
        self.lock_state().pixels.clone()
    }

    /// Returns the RGBA8 pixel at `(x, y)`, or `None` if out of bounds.
    pub fn pixel_at(&self, x: u32, y: u32) -> Option<ColorRgba> {
        let state = self.lock_state();
        let offset = state.pixel_offset(x, y)?;
        Some(ColorRgba {
            r: state.pixels[offset],
            g: state.pixels[offset + 1],
            b: state.pixels[offset + 2],
            a: state.pixels[offset + 3],
        })
    }

    /// Returns the number of frames successfully presented via [`DisplayOutput::present_frame`].
    pub fn presented_frames(&self) -> usize {
        self.lock_state().presented_frames
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, SimState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Default for SimDisplayOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl DisplayOutput for SimDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        self.lock_state().viewport_spec()
    }

    fn present_frame(
        &self,
        epoch: u64,
        _mode: CompositorMode,
        _dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        let mut state = self.lock_state();
        check_surface_epoch(state.surface_epoch, epoch)?;
        if let Some(token) = interop {
            check_surface_epoch(state.surface_epoch, token.surface_epoch())?;
        }
        state.presented_frames = state.presented_frames.saturating_add(1);
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        let mut state = self.lock_state();
        state.surface_epoch = new_epoch;
        state.textures.clear();
        state.viewport_spec()
    }
}

impl DisplaySurfacePort for SimDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        self.lock_state().viewport_spec()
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
        let mut state = self.lock_state();
        check_surface_epoch(state.surface_epoch, epoch)?;
        if w == 0 || h == 0 {
            return Err(SurfaceError::UploadFailed {
                message: format!("texture dimensions must be non-zero, got {w}x{h}"),
            });
        }
        let bpp = match fmt {
            TextureFormat::Rgba8 => 4usize,
            TextureFormat::Alpha8 => 1usize,
        };
        let expected = (w as usize)
            .checked_mul(h as usize)
            .and_then(|px| px.checked_mul(bpp))
            .ok_or_else(|| SurfaceError::UploadFailed {
                message: format!("texture byte size overflow for {w}x{h}"),
            })?;
        if bytes.len() != expected {
            return Err(SurfaceError::UploadFailed {
                message: format!(
                    "texture byte length mismatch for {fmt:?} {w}x{h}: expected {expected}, got {}",
                    bytes.len()
                ),
            });
        }
        state.textures.insert(
            key,
            CachedTexture {
                width: w,
                height: h,
                format: fmt,
                bytes,
            },
        );
        Ok(())
    }

    fn submit_ui_frame(&self, frame: UiFrame) -> Result<(), SurfaceError> {
        self.render_frame(&frame)
    }
}

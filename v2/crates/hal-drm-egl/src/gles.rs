//! GLES 2.0 6-op shader builders, injectable `GlesApi` vtable, and `GlesRenderer`.
//!
//! Law 3: raw GL constants, shader sources, and GLES runtime soname live solely
//! inside `hal-drm-egl`. All shaders stay GLES 2.0 compatible without multi-pass
//! effects or offscreen render targets.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use contracts::common::RectU32;
use contracts::display::{ColorRgba, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame};

use crate::{lock_unpoisoned, DrmError};

/// GLES 2.0 single-channel alpha texture format (`GL_ALPHA`).
pub const GL_ALPHA: u32 = 0x1906;
/// GLES 2.0 four-channel RGBA texture format (`GL_RGBA`).
pub const GL_RGBA: u32 = 0x1908;
/// GLES 2.0 pixel store unpack alignment parameter (`GL_UNPACK_ALIGNMENT`).
pub const GL_UNPACK_ALIGNMENT: u32 = 0x0CF5;
/// GLES 2.0 scissor test capability (`GL_SCISSOR_TEST`).
pub const GL_SCISSOR_TEST: u32 = 0x0C11;
/// Runtime shared library soname for OpenGL ES 2.0.
pub const LIBGLESV2_SONAME: &str = "libGLESv2.so.2";

/// Static GLSL ES 1.00 vertex and fragment source pair for a shader program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShaderProgramSource {
    pub vertex: &'static str,
    pub fragment: &'static str,
}

const COMMON_QUAD_VERT: &str = "\
attribute vec2 a_pos;
attribute vec2 a_uv;
uniform vec4 u_rect;
uniform vec2 u_viewport;
varying vec2 v_uv;
void main() {
    vec2 px = u_rect.xy + a_pos * u_rect.zw;
    vec2 ndc = (px / u_viewport) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    v_uv = a_uv;
}
";

/// Rounded-rectangle signed distance field shader (GLES 2.0).
pub fn rect_sdf_shader() -> ShaderProgramSource {
    ShaderProgramSource {
        vertex: COMMON_QUAD_VERT,
        fragment: "\
precision mediump float;
varying vec2 v_uv;
uniform vec4 u_color;
uniform vec2 u_size;
uniform float u_radius;
void main() {
    vec2 p = (v_uv - 0.5) * u_size;
    vec2 half_size = u_size * 0.5 - vec2(u_radius);
    vec2 d = abs(p) - max(half_size, vec2(0.0));
    float dist = length(max(d, vec2(0.0))) + min(max(d.x, d.y), 0.0) - u_radius;
    float alpha = 1.0 - smoothstep(-0.75, 0.75, dist);
    gl_FragColor = vec4(u_color.rgb, u_color.a * alpha);
}
",
    }
}

/// Linear gradient shader (GLES 2.0).
pub fn linear_gradient_shader() -> ShaderProgramSource {
    ShaderProgramSource {
        vertex: COMMON_QUAD_VERT,
        fragment: "\
precision mediump float;
varying vec2 v_uv;
uniform vec4 u_start_color;
uniform vec4 u_end_color;
uniform float u_angle_deg;
void main() {
    float rad = radians(u_angle_deg);
    vec2 dir = vec2(cos(rad), sin(rad));
    float t = clamp(dot(v_uv - 0.5, dir) + 0.5, 0.0, 1.0);
    gl_FragColor = mix(u_start_color, u_end_color, t);
}
",
    }
}

/// Analytical drop-shadow quad shader (GLES 2.0, single pass).
pub fn shadow_quad_shader() -> ShaderProgramSource {
    ShaderProgramSource {
        vertex: COMMON_QUAD_VERT,
        fragment: "\
precision mediump float;
varying vec2 v_uv;
uniform vec4 u_color;
uniform vec2 u_size;
uniform float u_spread;
uniform float u_radius;
void main() {
    vec2 p = (v_uv - 0.5) * u_size;
    vec2 inner = max(u_size * 0.5 - vec2(u_spread + u_radius), vec2(0.0));
    vec2 d = abs(p) - inner;
    float dist = length(max(d, vec2(0.0))) + min(max(d.x, d.y), 0.0) - u_radius;
    float falloff = 1.0 - smoothstep(0.0, max(u_spread, 0.001), dist);
    gl_FragColor = vec4(u_color.rgb, u_color.a * falloff * falloff);
}
",
    }
}

/// Textured quad shader supporting `Alpha8` glyph atlas swizzle via `u_is_alpha8`.
pub fn textured_quad_shader() -> ShaderProgramSource {
    ShaderProgramSource {
        vertex: COMMON_QUAD_VERT,
        fragment: "\
precision mediump float;
varying vec2 v_uv;
uniform sampler2D u_tex;
uniform vec4 u_src_uv;
uniform vec4 u_tint;
uniform float u_is_alpha8;
void main() {
    vec2 uv = mix(u_src_uv.xy, u_src_uv.zw, v_uv);
    vec4 texel = texture2D(u_tex, uv);
    vec3 rgb = mix(texel.rgb * u_tint.rgb, u_tint.rgb, u_is_alpha8);
    gl_FragColor = vec4(rgb, texel.a * u_tint.a);
}
",
    }
}

/// Injectable GLES 2.0 command boundary for deterministic offline rendering tests.
pub trait GlesApi: Send + Sync {
    fn gen_texture(&self) -> Result<u32, DrmError>;
    fn bind_texture(&self, texture_id: u32);
    fn pixel_storei(&self, pname: u32, param: i32);
    fn tex_image_2d(
        &self,
        width: u32,
        height: u32,
        format: u32,
        pixels: &[u8],
    ) -> Result<(), DrmError>;
    fn use_program(&self, program_name: &str);
    fn set_uniform_f32(&self, name: &str, value: f32);
    fn set_uniform_vec4(&self, _name: &str, _value: [f32; 4]) {}
    fn delete_texture(&self, _texture_id: u32) {}
    fn set_scissor(&self, x: i32, y: i32, width: i32, height: i32);
    fn enable_scissor(&self, enabled: bool);
    fn draw_quad(&self, op_kind: &str, dst: RectU32, color: ColorRgba);
}

#[derive(Clone, Copy, Debug)]
struct UploadedTexture {
    id: u32,
    format: TextureFormat,
}

/// Records `UiFrame` 6-op draw streams and texture uploads against a [`GlesApi`].
pub struct GlesRenderer {
    gl: Arc<dyn GlesApi>,
    textures: Mutex<HashMap<TextureKey, UploadedTexture>>,
}

impl GlesRenderer {
    /// Creates a new renderer bound to the provided [`GlesApi`] backend.
    pub fn new(gl: Arc<dyn GlesApi>) -> Self {
        Self {
            gl,
            textures: Mutex::new(HashMap::new()),
        }
    }

    /// Uploads a texture image into GLES storage and caches its ID by `key`.
    pub fn upload_texture(
        &self,
        key: TextureKey,
        width: u32,
        height: u32,
        format: TextureFormat,
        bytes: &[u8],
    ) -> Result<u32, SurfaceError> {
        let (gl_format, alignment, bpp) = match format {
            TextureFormat::Alpha8 => (GL_ALPHA, 1i32, 1usize),
            TextureFormat::Rgba8 => (GL_RGBA, 4i32, 4usize),
        };
        let expected_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(bpp))
            .ok_or_else(|| SurfaceError::UploadFailed {
                message: format!("texture dimensions overflow: {width}x{height}"),
            })?;
        if width == 0 || height == 0 || bytes.len() != expected_len {
            return Err(SurfaceError::UploadFailed {
                message: format!(
                    "invalid texture payload for {width}x{height} {format:?}: expected {expected_len} bytes, got {}",
                    bytes.len()
                ),
            });
        }

        let texture_id = self.gl.gen_texture().map_err(upload_err)?;
        self.gl.bind_texture(texture_id);
        self.gl.pixel_storei(GL_UNPACK_ALIGNMENT, alignment);
        if let Err(err) = self.gl.tex_image_2d(width, height, gl_format, bytes) {
            self.gl.delete_texture(texture_id);
            return Err(upload_err(err));
        }

        let previous = lock_unpoisoned(&self.textures).insert(
            key,
            UploadedTexture {
                id: texture_id,
                format,
            },
        );
        if let Some(prev) = previous {
            self.gl.delete_texture(prev.id);
        }
        Ok(texture_id)
    }

    /// Executes a `UiFrame` draw stream and returns the number of emitted draw ops.
    pub fn render_frame(&self, frame: &UiFrame) -> Result<usize, SurfaceError> {
        let mut clip_stack: Vec<RectU32> = Vec::new();
        let mut drawn = 0usize;

        for op in &frame.ops {
            match op {
                DrawOp::Rect { dst, color, radius } => {
                    self.gl.use_program("rect_sdf");
                    self.gl.set_uniform_f32("u_radius", *radius);
                    self.gl.draw_quad("rect", *dst, *color);
                    drawn += 1;
                }
                DrawOp::LinearGradient {
                    dst,
                    start,
                    end,
                    angle_deg,
                } => {
                    self.gl.use_program("linear_gradient");
                    self.gl
                        .set_uniform_vec4("u_start_color", color_to_vec4(*start));
                    self.gl.set_uniform_vec4("u_end_color", color_to_vec4(*end));
                    self.gl.set_uniform_f32("u_angle_deg", *angle_deg);
                    self.gl.draw_quad("linear_gradient", *dst, *start);
                    drawn += 1;
                }
                DrawOp::ShadowQuad {
                    dst,
                    color,
                    spread,
                    radius,
                } => {
                    self.gl.use_program("shadow_quad");
                    self.gl.set_uniform_f32("u_spread", *spread);
                    self.gl.set_uniform_f32("u_radius", *radius);
                    self.gl.draw_quad("shadow_quad", *dst, *color);
                    drawn += 1;
                }
                DrawOp::TexturedQuad {
                    key,
                    src_uv,
                    dst,
                    tint,
                } => {
                    let uploaded = lock_unpoisoned(&self.textures)
                        .get(key)
                        .copied()
                        .ok_or_else(|| SurfaceError::UploadFailed {
                            message: format!("texture key not uploaded: {key:?}"),
                        })?;
                    self.gl.use_program("textured_quad");
                    self.gl.bind_texture(uploaded.id);
                    self.gl.set_uniform_vec4(
                        "u_src_uv",
                        [src_uv.u0, src_uv.v0, src_uv.u1, src_uv.v1],
                    );
                    let is_alpha8 = match uploaded.format {
                        TextureFormat::Alpha8 => 1.0,
                        TextureFormat::Rgba8 => 0.0,
                    };
                    self.gl.set_uniform_f32("u_is_alpha8", is_alpha8);
                    self.gl.draw_quad("textured_quad", *dst, *tint);
                    drawn += 1;
                }
                DrawOp::PushClip { rect } => {
                    let active = match clip_stack.last().copied() {
                        Some(parent) => intersect_rect(parent, *rect),
                        None => {
                            self.gl.enable_scissor(true);
                            *rect
                        }
                    };
                    self.gl.set_scissor(
                        active.x as i32,
                        active.y as i32,
                        active.width as i32,
                        active.height as i32,
                    );
                    clip_stack.push(active);
                }
                DrawOp::PopClip => {
                    clip_stack.pop();
                    if let Some(parent) = clip_stack.last().copied() {
                        self.gl.set_scissor(
                            parent.x as i32,
                            parent.y as i32,
                            parent.width as i32,
                            parent.height as i32,
                        );
                    } else {
                        self.gl.enable_scissor(false);
                    }
                }
            }
        }

        Ok(drawn)
    }
}

impl Drop for GlesRenderer {
    fn drop(&mut self) {
        let mut textures = lock_unpoisoned(&self.textures);
        for (_, uploaded) in textures.drain() {
            self.gl.delete_texture(uploaded.id);
        }
    }
}

fn color_to_vec4(c: ColorRgba) -> [f32; 4] {
    [
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0,
        c.a as f32 / 255.0,
    ]
}

fn upload_err(err: DrmError) -> SurfaceError {
    SurfaceError::UploadFailed {
        message: err.to_string(),
    }
}

fn intersect_rect(a: RectU32, b: RectU32) -> RectU32 {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.x.saturating_add(a.width).min(b.x.saturating_add(b.width));
    let y1 = a
        .y
        .saturating_add(a.height)
        .min(b.y.saturating_add(b.height));
    RectU32 {
        x: x0,
        y: y0,
        width: x1.saturating_sub(x0),
        height: y1.saturating_sub(y0),
    }
}

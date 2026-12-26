//! Offline `[test-writer]` acceptance tests for Wave 2 slice `R6b` (`hal_drm_egl`):
//! - GLES 2.0 shader source builders for the 6-op UI draw stream (rounded rect SDF,
//!   linear gradient, analytical shadow quad, textured quad with `u_is_alpha8` swizzle,
//!   zero blur / zero FBO).
//! - `GlesRenderer` texture upload (`Alpha8` -> `GL_ALPHA` with `GL_UNPACK_ALIGNMENT = 1`,
//!   `Rgba8` -> `GL_RGBA` with `GL_UNPACK_ALIGNMENT = 4`), `glScissor` clip stack
//!   (`PushClip` / `PopClip` with nested intersection and restore), and 6-op `UiFrame`
//!   draw recording against an injectable fake `GlesApi` vtable.
//! - EGL surface binding (`bind_egl_surface` / `active_surface`) on `DrmGbmEglBackend`
//!   enabling clean `swap_buffers` / `page_flip` and RAII teardown before `terminate_egl`.
//!
//! Expected public API additions to `hal_drm_egl`:
//!
//! ```rust
//! use std::sync::Arc;
//! use contracts::common::RectU32;
//! use contracts::display::{ColorRgba, SurfaceError, TextureFormat, TextureKey, UiFrame};
//! use crate::DrmError;
//!
//! pub const GL_ALPHA: u32 = 0x1906;
//! pub const GL_RGBA: u32 = 0x1908;
//! pub const GL_UNPACK_ALIGNMENT: u32 = 0x0CF5;
//! pub const GL_SCISSOR_TEST: u32 = 0x0C11;
//! pub const LIBGLESV2_SONAME: &str = "libGLESv2.so.2";
//!
//! pub struct ShaderProgramSource {
//!     pub vertex: &'static str,
//!     pub fragment: &'static str,
//! }
//!
//! pub fn rect_sdf_shader() -> ShaderProgramSource;
//! pub fn linear_gradient_shader() -> ShaderProgramSource;
//! pub fn shadow_quad_shader() -> ShaderProgramSource;
//! pub fn textured_quad_shader() -> ShaderProgramSource;
//!
//! pub trait GlesApi: Send + Sync {
//!     fn gen_texture(&self) -> Result<u32, DrmError>;
//!     fn bind_texture(&self, texture_id: u32);
//!     fn pixel_storei(&self, pname: u32, param: i32);
//!     fn tex_image_2d(
//!         &self,
//!         width: u32,
//!         height: u32,
//!         format: u32,
//!         pixels: &[u8],
//!     ) -> Result<(), DrmError>;
//!     fn use_program(&self, program_name: &str);
//!     fn set_uniform_f32(&self, name: &str, value: f32);
//!     fn set_scissor(&self, x: i32, y: i32, width: i32, height: i32);
//!     fn enable_scissor(&self, enabled: bool);
//!     fn draw_quad(&self, op_kind: &str, dst: RectU32, color: ColorRgba);
//! }
//!
//! pub struct GlesRenderer { /* ... */ }
//! impl GlesRenderer {
//!     pub fn new(gl: Arc<dyn GlesApi>) -> Self;
//!     pub fn upload_texture(
//!         &self,
//!         key: TextureKey,
//!         width: u32,
//!         height: u32,
//!         format: TextureFormat,
//!         bytes: &[u8],
//!     ) -> Result<u32, SurfaceError>;
//!     pub fn render_frame(&self, frame: &UiFrame) -> Result<usize, SurfaceError>;
//! }
//!
//! // Default methods added to `DrmGbmEglApi` (preserving R6a fake compatibility):
//! // fn create_egl_surface(&self, _egl_handle: u64, _width: u32, _height: u32) -> Result<u64, DrmError>;
//! // fn make_current(&self, _egl_handle: u64, _surface_handle: u64) -> Result<(), DrmError>;
//! // fn destroy_egl_surface(&self, _egl_handle: u64, _surface_handle: u64);
//! //
//! // Methods added to `DrmGbmEglBackend`:
//! // pub fn bind_egl_surface(&self) -> Result<u64, DrmError>;
//! // pub fn active_surface(&self) -> Option<u64>;
//! ```

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::display::{
    ColorRgba, DrawOp, SurfaceError, TextureFormat, TextureKey, UiFrame, UvRect,
};
use hal_drm_egl::{
    linear_gradient_shader, rect_sdf_shader, shadow_quad_shader, textured_quad_shader,
    DrmDisplayBackend, DrmError, DrmGbmEglApi, DrmGbmEglBackend, GlesApi, GlesRenderer,
    ShaderProgramSource, GL_ALPHA, GL_RGBA, GL_SCISSOR_TEST, GL_UNPACK_ALIGNMENT, LIBGLESV2_SONAME,
};

#[derive(Clone, Debug, PartialEq)]
enum GlCall {
    GenTexture(u32),
    BindTexture(u32),
    PixelStorei {
        pname: u32,
        param: i32,
    },
    TexImage2d {
        width: u32,
        height: u32,
        format: u32,
        byte_len: usize,
    },
    UseProgram(String),
    UniformF32 {
        name: String,
        bits: u32,
    },
    EnableScissor(bool),
    Scissor {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
    DrawQuad {
        op_kind: String,
        dst: RectU32,
        color: ColorRgba,
    },
}

#[derive(Default)]
struct FakeGlesState {
    next_tex_id: u32,
    calls: Vec<GlCall>,
}

struct FakeGlesApi {
    state: Mutex<FakeGlesState>,
}

impl FakeGlesApi {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(FakeGlesState {
                next_tex_id: 1,
                calls: Vec::new(),
            }),
        })
    }

    fn calls(&self) -> Vec<GlCall> {
        self.state.lock().expect("lock fake gl").calls.clone()
    }
}

impl GlesApi for FakeGlesApi {
    fn gen_texture(&self) -> Result<u32, DrmError> {
        let mut s = self.state.lock().expect("lock fake gl");
        let id = s.next_tex_id;
        s.next_tex_id += 1;
        s.calls.push(GlCall::GenTexture(id));
        Ok(id)
    }

    fn bind_texture(&self, texture_id: u32) {
        self.state
            .lock()
            .expect("lock fake gl")
            .calls
            .push(GlCall::BindTexture(texture_id));
    }

    fn pixel_storei(&self, pname: u32, param: i32) {
        self.state
            .lock()
            .expect("lock fake gl")
            .calls
            .push(GlCall::PixelStorei { pname, param });
    }

    fn tex_image_2d(
        &self,
        width: u32,
        height: u32,
        format: u32,
        pixels: &[u8],
    ) -> Result<(), DrmError> {
        self.state
            .lock()
            .expect("lock fake gl")
            .calls
            .push(GlCall::TexImage2d {
                width,
                height,
                format,
                byte_len: pixels.len(),
            });
        Ok(())
    }

    fn use_program(&self, program_name: &str) {
        self.state
            .lock()
            .expect("lock fake gl")
            .calls
            .push(GlCall::UseProgram(program_name.to_string()));
    }

    fn set_uniform_f32(&self, name: &str, value: f32) {
        self.state
            .lock()
            .expect("lock fake gl")
            .calls
            .push(GlCall::UniformF32 {
                name: name.to_string(),
                bits: value.to_bits(),
            });
    }

    fn set_scissor(&self, x: i32, y: i32, width: i32, height: i32) {
        self.state
            .lock()
            .expect("lock fake gl")
            .calls
            .push(GlCall::Scissor {
                x,
                y,
                width,
                height,
            });
    }

    fn enable_scissor(&self, enabled: bool) {
        self.state
            .lock()
            .expect("lock fake gl")
            .calls
            .push(GlCall::EnableScissor(enabled));
    }

    fn draw_quad(&self, op_kind: &str, dst: RectU32, color: ColorRgba) {
        self.state
            .lock()
            .expect("lock fake gl")
            .calls
            .push(GlCall::DrawQuad {
                op_kind: op_kind.to_string(),
                dst,
                color,
            });
    }
}

fn assert_gles2_no_blur_no_fbo(name: &str, src: &ShaderProgramSource) {
    assert!(!src.vertex.is_empty(), "{name} vertex shader must be non-empty");
    assert!(!src.fragment.is_empty(), "{name} fragment shader must be non-empty");
    assert!(
        src.fragment.contains("gl_FragColor"),
        "{name} fragment shader must target GLES 2.0 gl_FragColor"
    );
    assert!(
        !src.vertex.contains("#version 300") && !src.fragment.contains("#version 300"),
        "{name} must stay GLES 2.0 compatible (no #version 300)"
    );
    let combined = format!("{}\n{}", src.vertex, src.fragment).to_ascii_lowercase();
    for forbidden in ["gaussian", "blur", "framebuffer", "renderbuffer", "fbo"] {
        assert!(
            !combined.contains(forbidden),
            "{name} shader must not reference `{forbidden}` (zero blur/FBO constraint)"
        );
    }
}

#[test]
fn gles2_constants_and_soname_match_spec() {
    assert_eq!(GL_ALPHA, 0x1906);
    assert_eq!(GL_RGBA, 0x1908);
    assert_eq!(GL_UNPACK_ALIGNMENT, 0x0CF5);
    assert_eq!(GL_SCISSOR_TEST, 0x0C11);
    assert_eq!(LIBGLESV2_SONAME, "libGLESv2.so.2");
}

#[test]
fn shader_builders_emit_gles2_sources_with_no_blur_or_fbo() {
    let rect = rect_sdf_shader();
    let grad = linear_gradient_shader();
    let shadow = shadow_quad_shader();
    let tex = textured_quad_shader();

    assert_gles2_no_blur_no_fbo("rect_sdf", &rect);
    assert_gles2_no_blur_no_fbo("linear_gradient", &grad);
    assert_gles2_no_blur_no_fbo("shadow_quad", &shadow);
    assert_gles2_no_blur_no_fbo("textured_quad", &tex);

    assert!(
        tex.fragment.contains("u_is_alpha8"),
        "textured_quad fragment shader must expose u_is_alpha8 swizzle uniform"
    );
}

#[test]
fn texture_upload_uses_gl_alpha_alignment_1_and_gl_rgba_alignment_4() {
    let gl = FakeGlesApi::new();
    let renderer = GlesRenderer::new(Arc::clone(&gl) as Arc<dyn GlesApi>);

    let alpha_bytes = vec![0x80u8; 5 * 3];
    let alpha_id = renderer
        .upload_texture(
            TextureKey::GlyphAtlas(7),
            5,
            3,
            TextureFormat::Alpha8,
            &alpha_bytes,
        )
        .expect("Alpha8 upload should succeed");
    assert_eq!(alpha_id, 1);

    let rgba_bytes = vec![0xFFu8; 2 * 2 * 4];
    let rgba_id = renderer
        .upload_texture(
            TextureKey::Asset {
                id: AssetId("poster-1".into()),
                variant: AssetVariant::Poster,
            },
            2,
            2,
            TextureFormat::Rgba8,
            &rgba_bytes,
        )
        .expect("Rgba8 upload should succeed");
    assert_eq!(rgba_id, 2);

    assert_eq!(
        gl.calls(),
        vec![
            GlCall::GenTexture(1),
            GlCall::BindTexture(1),
            GlCall::PixelStorei {
                pname: GL_UNPACK_ALIGNMENT,
                param: 1,
            },
            GlCall::TexImage2d {
                width: 5,
                height: 3,
                format: GL_ALPHA,
                byte_len: 15,
            },
            GlCall::GenTexture(2),
            GlCall::BindTexture(2),
            GlCall::PixelStorei {
                pname: GL_UNPACK_ALIGNMENT,
                param: 4,
            },
            GlCall::TexImage2d {
                width: 2,
                height: 2,
                format: GL_RGBA,
                byte_len: 16,
            },
        ]
    );
}

#[test]
fn texture_upload_rejects_mismatched_buffer_length() {
    let gl = FakeGlesApi::new();
    let renderer = GlesRenderer::new(Arc::clone(&gl) as Arc<dyn GlesApi>);

    let err_alpha = renderer.upload_texture(
        TextureKey::GlyphAtlas(1),
        4,
        4,
        TextureFormat::Alpha8,
        &[0u8; 10],
    );
    assert!(matches!(err_alpha, Err(SurfaceError::UploadFailed { .. })));

    let err_rgba = renderer.upload_texture(
        TextureKey::Asset {
            id: AssetId("thumb-bad".into()),
            variant: AssetVariant::Thumb,
        },
        4,
        4,
        TextureFormat::Rgba8,
        &[0u8; 16],
    );
    assert!(matches!(err_rgba, Err(SurfaceError::UploadFailed { .. })));
    assert!(gl.calls().is_empty(), "invalid upload must not issue GL calls");
}

#[test]
fn render_frame_records_all_six_draw_ops_scissor_stack_and_alpha8_swizzle() {
    let gl = FakeGlesApi::new();
    let renderer = GlesRenderer::new(Arc::clone(&gl) as Arc<dyn GlesApi>);

    let glyph_key = TextureKey::GlyphAtlas(42);
    let glyph_tex = renderer
        .upload_texture(glyph_key.clone(), 4, 4, TextureFormat::Alpha8, &[255u8; 16])
        .expect("upload glyph atlas");
    let asset_key = TextureKey::Asset {
        id: AssetId("card-9".into()),
        variant: AssetVariant::Thumb,
    };
    let asset_tex = renderer
        .upload_texture(asset_key.clone(), 2, 2, TextureFormat::Rgba8, &[255u8; 16])
        .expect("upload asset texture");

    let white = ColorRgba {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    let frame = UiFrame {
        frame_id: 1,
        surface_epoch: 1,
        viewport: RectU32 {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        },
        dirty_rects: vec![],
        ops: vec![
            DrawOp::Rect {
                dst: RectU32 {
                    x: 10,
                    y: 20,
                    width: 200,
                    height: 100,
                },
                color: white,
                radius: 8.0,
            },
            DrawOp::PushClip {
                rect: RectU32 {
                    x: 100,
                    y: 100,
                    width: 400,
                    height: 300,
                },
            },
            DrawOp::LinearGradient {
                dst: RectU32 {
                    x: 100,
                    y: 100,
                    width: 400,
                    height: 300,
                },
                start: white,
                end: ColorRgba {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 255,
                },
                angle_deg: 90.0,
            },
            DrawOp::PushClip {
                rect: RectU32 {
                    x: 200,
                    y: 150,
                    width: 500,
                    height: 100,
                },
            },
            DrawOp::ShadowQuad {
                dst: RectU32 {
                    x: 210,
                    y: 160,
                    width: 120,
                    height: 60,
                },
                color: ColorRgba {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 128,
                },
                spread: 6.0,
                radius: 10.0,
            },
            DrawOp::TexturedQuad {
                key: glyph_key,
                src_uv: UvRect {
                    u0: 0.0,
                    v0: 0.0,
                    u1: 1.0,
                    v1: 1.0,
                },
                dst: RectU32 {
                    x: 220,
                    y: 170,
                    width: 32,
                    height: 32,
                },
                tint: white,
            },
            DrawOp::PopClip,
            DrawOp::TexturedQuad {
                key: asset_key,
                src_uv: UvRect {
                    u0: 0.0,
                    v0: 0.0,
                    u1: 1.0,
                    v1: 1.0,
                },
                dst: RectU32 {
                    x: 120,
                    y: 120,
                    width: 64,
                    height: 64,
                },
                tint: white,
            },
            DrawOp::PopClip,
        ],
    };

    let drawn = renderer
        .render_frame(&frame)
        .expect("render_frame should succeed");
    assert_eq!(drawn, 5, "5 draw ops emitted (2 PushClip + 2 PopClip excluded)");

    let calls = gl.calls();

    // First PushClip enables scissor at (100, 100, 400, 300).
    let pos_enable_on = calls
        .iter()
        .position(|c| matches!(c, GlCall::EnableScissor(true)))
        .expect("PushClip must enable scissor test");
    let pos_outer = calls
        .iter()
        .position(|c| {
            matches!(
                c,
                GlCall::Scissor {
                    x: 100,
                    y: 100,
                    width: 400,
                    height: 300
                }
            )
        })
        .expect("outer scissor rect missing");
    assert!(pos_enable_on < pos_outer);

    // Nested PushClip intersects (100,100,400,300) and (200,150,500,100) => (200,150,300,100).
    let pos_inner = calls
        .iter()
        .position(|c| {
            matches!(
                c,
                GlCall::Scissor {
                    x: 200,
                    y: 150,
                    width: 300,
                    height: 100
                }
            )
        })
        .expect("nested intersected scissor rect missing");
    assert!(pos_outer < pos_inner);

    // First PopClip restores outer scissor rect; second PopClip disables scissor test.
    let pos_restore = calls[pos_inner + 1..]
        .iter()
        .enumerate()
        .find_map(|(offset, c)| {
            matches!(
                c,
                GlCall::Scissor {
                    x: 100,
                    y: 100,
                    width: 400,
                    height: 300
                }
            )
            .then_some(pos_inner + 1 + offset)
        })
        .expect("PopClip must restore parent scissor rect");
    let pos_enable_off = calls[pos_restore + 1..]
        .iter()
        .enumerate()
        .find_map(|(offset, c)| {
            matches!(c, GlCall::EnableScissor(false)).then_some(pos_restore + 1 + offset)
        })
        .expect("final PopClip must disable scissor test");
    assert!(pos_enable_off > pos_restore);

    // Alpha8 glyph quad binds glyph texture and sets u_is_alpha8 = 1.0.
    let pos_glyph_bind = calls[pos_inner..]
        .iter()
        .enumerate()
        .find_map(|(offset, c)| {
            matches!(c, GlCall::BindTexture(id) if *id == glyph_tex).then_some(pos_inner + offset)
        })
        .expect("glyph quad must bind glyph texture");
    let pos_alpha_on = calls[pos_glyph_bind + 1..]
        .iter()
        .enumerate()
        .find_map(|(offset, c)| {
            matches!(
                c,
                GlCall::UniformF32 { name, bits }
                    if name == "u_is_alpha8" && *bits == 1.0f32.to_bits()
            )
            .then_some(pos_glyph_bind + 1 + offset)
        })
        .expect("Alpha8 quad must set u_is_alpha8 = 1.0");
    assert!(pos_alpha_on > pos_glyph_bind);

    // Rgba8 asset quad binds asset texture and sets u_is_alpha8 = 0.0.
    let pos_asset_bind = calls[pos_restore..]
        .iter()
        .enumerate()
        .find_map(|(offset, c)| {
            matches!(c, GlCall::BindTexture(id) if *id == asset_tex).then_some(pos_restore + offset)
        })
        .expect("asset quad must bind asset texture");
    let pos_alpha_off = calls[pos_asset_bind + 1..]
        .iter()
        .enumerate()
        .find_map(|(offset, c)| {
            matches!(
                c,
                GlCall::UniformF32 { name, bits }
                    if name == "u_is_alpha8" && *bits == 0.0f32.to_bits()
            )
            .then_some(pos_asset_bind + 1 + offset)
        })
        .expect("Rgba8 quad must set u_is_alpha8 = 0.0");
    assert!(pos_alpha_off > pos_asset_bind);

    // All 4 draw op kinds emitted (5 total draw calls).
    let draw_kinds: Vec<&str> = calls
        .iter()
        .filter_map(|c| match c {
            GlCall::DrawQuad { op_kind, .. } => Some(op_kind.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(draw_kinds.len(), 5);
}

#[derive(Default)]
struct SurfaceFakeState {
    events: Vec<String>,
    bound_surface: Option<u64>,
    flips: usize,
}

struct SurfaceFakeApi {
    state: Mutex<SurfaceFakeState>,
}

impl SurfaceFakeApi {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(SurfaceFakeState::default()),
        })
    }

    fn events(&self) -> Vec<String> {
        self.state.lock().expect("lock surface fake").events.clone()
    }

    fn flips(&self) -> usize {
        self.state.lock().expect("lock surface fake").flips
    }
}

impl DrmGbmEglApi for SurfaceFakeApi {
    fn open_drm(&self, _card_path: &str) -> Result<u64, DrmError> {
        self.state
            .lock()
            .expect("lock surface fake")
            .events
            .push("open_drm".into());
        Ok(10)
    }

    fn create_gbm_device(&self, _drm_fd: u64) -> Result<u64, DrmError> {
        self.state
            .lock()
            .expect("lock surface fake")
            .events
            .push("create_gbm_device".into());
        Ok(20)
    }

    fn init_egl(&self, _gbm_device: u64) -> Result<u64, DrmError> {
        self.state
            .lock()
            .expect("lock surface fake")
            .events
            .push("init_egl".into());
        Ok(30)
    }

    fn create_egl_surface(
        &self,
        egl_handle: u64,
        width: u32,
        height: u32,
    ) -> Result<u64, DrmError> {
        assert_eq!(egl_handle, 30);
        self.state
            .lock()
            .expect("lock surface fake")
            .events
            .push(format!("create_egl_surface:{width}x{height}"));
        Ok(40)
    }

    fn make_current(&self, egl_handle: u64, surface_handle: u64) -> Result<(), DrmError> {
        assert_eq!(egl_handle, 30);
        let mut s = self.state.lock().expect("lock surface fake");
        s.bound_surface = Some(surface_handle);
        s.events.push(format!("make_current:{surface_handle}"));
        Ok(())
    }

    fn destroy_egl_surface(&self, egl_handle: u64, surface_handle: u64) {
        assert_eq!(egl_handle, 30);
        let mut s = self.state.lock().expect("lock surface fake");
        if s.bound_surface == Some(surface_handle) {
            s.bound_surface = None;
        }
        s.events
            .push(format!("destroy_egl_surface:{surface_handle}"));
    }

    fn page_flip(&self, _egl_handle: u64, _width: u32, _height: u32) -> Result<(), DrmError> {
        let mut s = self.state.lock().expect("lock surface fake");
        if s.bound_surface.is_none() {
            return Err(DrmError::Unsupported(
                "no active bound EGL surface".into(),
            ));
        }
        s.flips += 1;
        s.events.push("page_flip".into());
        Ok(())
    }

    fn get_proc_address(&self, _symbol: &str) -> *const c_void {
        std::ptr::null()
    }

    fn terminate_egl(&self, _egl_handle: u64) {
        self.state
            .lock()
            .expect("lock surface fake")
            .events
            .push("terminate_egl".into());
    }

    fn destroy_gbm_device(&self, _gbm_device: u64) {
        self.state
            .lock()
            .expect("lock surface fake")
            .events
            .push("destroy_gbm_device".into());
    }

    fn close_drm(&self, _drm_fd: u64) {
        self.state
            .lock()
            .expect("lock surface fake")
            .events
            .push("close_drm".into());
    }
}

#[test]
fn egl_surface_binding_enables_swap_buffers_and_tears_down_before_terminate() {
    let api = SurfaceFakeApi::new();
    {
        let backend = DrmGbmEglBackend::new(
            Arc::clone(&api) as Arc<dyn DrmGbmEglApi>,
            "/dev/dri/card0",
            1920,
            1080,
        )
        .expect("init fake backend");

        assert_eq!(backend.active_surface(), None);
        assert!(
            backend.swap_buffers(1).is_err(),
            "swap_buffers without bound surface must fail"
        );
        assert_eq!(api.flips(), 0);

        let surface = backend
            .bind_egl_surface()
            .expect("bind_egl_surface should succeed");
        assert_eq!(surface, 40);
        assert_eq!(backend.active_surface(), Some(40));

        assert_eq!(backend.swap_buffers(1), Ok(()));
        assert_eq!(backend.flip_count(), 1);
        assert_eq!(api.flips(), 1);
    }

    assert_eq!(
        api.events(),
        vec![
            "open_drm",
            "create_gbm_device",
            "init_egl",
            "create_egl_surface:1920x1080",
            "make_current:40",
            "page_flip",
            "destroy_egl_surface:40",
            "terminate_egl",
            "destroy_gbm_device",
            "close_drm",
        ]
    );
}

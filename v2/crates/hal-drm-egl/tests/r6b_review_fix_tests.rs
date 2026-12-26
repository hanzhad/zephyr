//! Regression tests for PR #140 review findings on `hal_drm_egl`:
//! 1. `LinearGradient` forwards both `u_start_color` and `u_end_color`, and
//!    `TexturedQuad` forwards `u_src_uv` via `GlesApi::set_uniform_vec4`.
//! 2. `upload_texture` deletes the previous GL texture ID when overwriting an
//!    existing key, and `GlesRenderer::drop` deletes all remaining textures.

use std::sync::{Arc, Mutex};

use contracts::common::{AssetId, AssetVariant, RectU32};
use contracts::display::{ColorRgba, DrawOp, TextureFormat, TextureKey, UiFrame, UvRect};
use hal_drm_egl::{DrmError, GlesApi, GlesRenderer};

#[derive(Default)]
struct RecordingGlesState {
    next_id: u32,
    uniforms_vec4: Vec<(String, [f32; 4])>,
    deleted_textures: Vec<u32>,
}

struct RecordingGlesApi {
    state: Mutex<RecordingGlesState>,
}

impl RecordingGlesApi {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(RecordingGlesState {
                next_id: 1,
                uniforms_vec4: Vec::new(),
                deleted_textures: Vec::new(),
            }),
        })
    }

    fn uniforms_vec4(&self) -> Vec<(String, [f32; 4])> {
        self.state.lock().expect("lock").uniforms_vec4.clone()
    }

    fn deleted_textures(&self) -> Vec<u32> {
        self.state.lock().expect("lock").deleted_textures.clone()
    }
}

impl GlesApi for RecordingGlesApi {
    fn gen_texture(&self) -> Result<u32, DrmError> {
        let mut s = self.state.lock().expect("lock");
        let id = s.next_id;
        s.next_id += 1;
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

    fn set_uniform_vec4(&self, name: &str, value: [f32; 4]) {
        self.state
            .lock()
            .expect("lock")
            .uniforms_vec4
            .push((name.to_string(), value));
    }

    fn delete_texture(&self, texture_id: u32) {
        self.state
            .lock()
            .expect("lock")
            .deleted_textures
            .push(texture_id);
    }

    fn set_scissor(&self, _x: i32, _y: i32, _width: i32, _height: i32) {}

    fn enable_scissor(&self, _enabled: bool) {}

    fn draw_quad(&self, _op_kind: &str, _dst: RectU32, _color: ColorRgba) {}
}

#[test]
fn linear_gradient_forwards_start_and_end_colors_and_textured_quad_forwards_src_uv() {
    let gl = RecordingGlesApi::new();
    let renderer = GlesRenderer::new(Arc::clone(&gl) as Arc<dyn GlesApi>);

    let key = TextureKey::Asset {
        id: AssetId("poster-1".into()),
        variant: AssetVariant::Thumb,
    };
    renderer
        .upload_texture(key.clone(), 2, 2, TextureFormat::Rgba8, &[255u8; 16])
        .expect("upload texture");

    let start = ColorRgba {
        r: 255,
        g: 0,
        b: 128,
        a: 255,
    };
    let end = ColorRgba {
        r: 0,
        g: 128,
        b: 255,
        a: 128,
    };
    let src_uv = UvRect {
        u0: 0.1,
        v0: 0.2,
        u1: 0.8,
        v1: 0.9,
    };
    let dst = RectU32 {
        x: 0,
        y: 0,
        width: 100,
        height: 50,
    };

    let frame = UiFrame {
        frame_id: 1,
        surface_epoch: 1,
        viewport: dst,
        dirty_rects: vec![],
        ops: vec![
            DrawOp::LinearGradient {
                dst,
                start,
                end,
                angle_deg: 45.0,
            },
            DrawOp::TexturedQuad {
                key,
                src_uv,
                dst,
                tint: ColorRgba {
                    r: 255,
                    g: 255,
                    b: 255,
                    a: 255,
                },
            },
        ],
    };

    let drawn = renderer.render_frame(&frame).expect("render_frame");
    assert_eq!(drawn, 2);

    let uniforms = gl.uniforms_vec4();
    let expected_start = [1.0, 0.0, 128.0 / 255.0, 1.0];
    let expected_end = [0.0, 128.0 / 255.0, 1.0, 128.0 / 255.0];
    let expected_uv = [0.1, 0.2, 0.8, 0.9];

    assert_eq!(
        uniforms,
        vec![
            ("u_start_color".to_string(), expected_start),
            ("u_end_color".to_string(), expected_end),
            ("u_src_uv".to_string(), expected_uv),
        ]
    );
}

#[test]
fn upload_texture_deletes_previous_id_on_overwrite_and_drop_deletes_remaining() {
    let gl = RecordingGlesApi::new();
    let key_a = TextureKey::GlyphAtlas(1);
    let key_b = TextureKey::GlyphAtlas(2);

    {
        let renderer = GlesRenderer::new(Arc::clone(&gl) as Arc<dyn GlesApi>);
        let id1 = renderer
            .upload_texture(key_a.clone(), 2, 2, TextureFormat::Alpha8, &[0u8; 4])
            .expect("upload 1");
        let id2 = renderer
            .upload_texture(key_b, 2, 2, TextureFormat::Alpha8, &[0u8; 4])
            .expect("upload 2");
        assert_eq!(id1, 1);
        assert_eq!(id2, 2);
        assert!(gl.deleted_textures().is_empty());

        let id3 = renderer
            .upload_texture(key_a, 2, 2, TextureFormat::Alpha8, &[1u8; 4])
            .expect("re-upload key_a");
        assert_eq!(id3, 3);
        assert_eq!(gl.deleted_textures(), vec![1]);
    }

    let mut deleted = gl.deleted_textures();
    deleted.sort_unstable();
    assert_eq!(deleted, vec![1, 2, 3]);
}

//! Regression tests for PR #140 follow-up review findings on `hal_drm_egl`:
//! 1. `textured_quad_shader().fragment` declares `uniform vec4 u_src_uv;`
//!    and samples via `mix(u_src_uv.xy, u_src_uv.zw, v_uv)`.
//! 2. `upload_texture` deletes the newly generated GL texture ID if
//!    `tex_image_2d` returns `Err`.

use std::sync::{Arc, Mutex};

use contracts::common::RectU32;
use contracts::display::{ColorRgba, SurfaceError, TextureFormat, TextureKey};
use hal_drm_egl::{textured_quad_shader, DrmError, GlesApi, GlesRenderer};

struct FailingTexImageGlesApi {
    next_id: Mutex<u32>,
    deleted_textures: Mutex<Vec<u32>>,
    fail_upload: bool,
}

impl FailingTexImageGlesApi {
    fn new(fail_upload: bool) -> Arc<Self> {
        Arc::new(Self {
            next_id: Mutex::new(42),
            deleted_textures: Mutex::new(Vec::new()),
            fail_upload,
        })
    }

    fn deleted_textures(&self) -> Vec<u32> {
        self.deleted_textures.lock().expect("lock").clone()
    }
}

impl GlesApi for FailingTexImageGlesApi {
    fn gen_texture(&self) -> Result<u32, DrmError> {
        let mut id = self.next_id.lock().expect("lock");
        let current = *id;
        *id += 1;
        Ok(current)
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
        if self.fail_upload {
            Err(DrmError::Unsupported(
                "simulated tex_image_2d failure".to_string(),
            ))
        } else {
            Ok(())
        }
    }

    fn use_program(&self, _program_name: &str) {}

    fn set_uniform_f32(&self, _name: &str, _value: f32) {}

    fn delete_texture(&self, texture_id: u32) {
        self.deleted_textures
            .lock()
            .expect("lock")
            .push(texture_id);
    }

    fn set_scissor(&self, _x: i32, _y: i32, _width: i32, _height: i32) {}

    fn enable_scissor(&self, _enabled: bool) {}

    fn draw_quad(&self, _op_kind: &str, _dst: RectU32, _color: ColorRgba) {}
}

#[test]
fn textured_quad_shader_declares_and_applies_u_src_uv() {
    let shader = textured_quad_shader();
    assert!(
        shader.fragment.contains("uniform vec4 u_src_uv;"),
        "fragment shader must declare uniform vec4 u_src_uv: {}",
        shader.fragment
    );
    assert!(
        shader.fragment.contains("mix(u_src_uv.xy, u_src_uv.zw, v_uv)"),
        "fragment shader must remap UVs with u_src_uv: {}",
        shader.fragment
    );
}

#[test]
fn upload_texture_deletes_texture_id_when_tex_image_2d_fails() {
    let gl = FailingTexImageGlesApi::new(true);
    let renderer = GlesRenderer::new(Arc::clone(&gl) as Arc<dyn GlesApi>);

    let err = renderer
        .upload_texture(
            TextureKey::GlyphAtlas(7),
            2,
            2,
            TextureFormat::Rgba8,
            &[0u8; 16],
        )
        .expect_err("upload_texture must propagate tex_image_2d error");

    assert!(matches!(err, SurfaceError::UploadFailed { .. }));
    assert_eq!(gl.deleted_textures(), vec![42]);
}

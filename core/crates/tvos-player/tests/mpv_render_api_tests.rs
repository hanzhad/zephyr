use std::ffi::{c_char, c_void};
use std::ptr;

use tvos_player::{MpvConfig, MpvEngine, MpvError};

unsafe extern "C" fn null_get_proc_address(_ctx: *mut c_void, _name: *const c_char) -> *mut c_void {
    ptr::null_mut()
}

#[test]
fn mpv_drm_config_uses_libmpv_vo_and_rejects_render_without_context() {
    let mpv = MpvEngine::new(MpvConfig::drm()).expect("create libmpv engine in DRM/render mode");
    assert!(!mpv.is_headless());
    assert_eq!(
        mpv.get_string_property("vo").expect("vo property"),
        "libmpv"
    );
    assert!(!mpv.has_render_context());
    assert_eq!(mpv.render_context_update(), 0);

    let err = mpv
        .render_to_fbo(0, 1920, 1080, true)
        .expect_err("render_to_fbo must fail before render context is created");
    assert!(
        matches!(err, MpvError::RenderContextNotInitialized),
        "expected RenderContextNotInitialized, got {err:?}"
    );
    drop(mpv);
}

#[test]
fn mpv_render_context_creation_fails_cleanly_without_gl_symbols() {
    let mut mpv = MpvEngine::new(MpvConfig::drm()).expect("create libmpv engine in DRM/render mode");
    let err = unsafe { mpv.init_opengl_render_context(null_get_proc_address, ptr::null_mut()) }
        .expect_err("null get_proc_address must fail render context init");
    assert!(
        matches!(err, MpvError::MpvCode { .. }),
        "expected MpvError::MpvCode, got {err:?}"
    );
    assert!(!mpv.has_render_context());
    mpv.destroy_render_context();
    assert!(!mpv.has_render_context());
}

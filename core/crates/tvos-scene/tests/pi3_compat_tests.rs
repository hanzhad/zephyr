use std::fs;
use std::path::PathBuf;

fn repo_core_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("core dir")
        .to_path_buf()
}

#[test]
fn egl_gbm_kms_includes_gles2_fallback_for_pi3_vc4() {
    let path = repo_core_dir().join("crates/tvos-scene/csrc/egl_gbm_kms.c");
    let src = fs::read_to_string(&path).expect("read egl_gbm_kms.c");
    assert!(
        src.contains("EGL_OPENGL_ES3_BIT"),
        "egl_gbm_kms.c must still prefer GLES 3.0 when available"
    );
    assert!(
        src.contains("EGL_OPENGL_ES2_BIT"),
        "egl_gbm_kms.c must fall back to EGL_OPENGL_ES2_BIT for Raspberry Pi 3B+ VideoCore IV"
    );
    assert!(
        src.contains("EGL_CONTEXT_CLIENT_VERSION, 2"),
        "egl_gbm_kms.c must create a GLES 2.0 context when GLES 3.0 is unavailable"
    );
}

#[test]
fn egl_headless_includes_gles2_fallback() {
    let path = repo_core_dir().join("crates/tvos-scene/csrc/egl_headless.c");
    let src = fs::read_to_string(&path).expect("read egl_headless.c");
    assert!(
        src.contains("EGL_OPENGL_ES2_BIT"),
        "egl_headless.c must fall back to EGL_OPENGL_ES2_BIT when GLES 3.0 is unavailable"
    );
    assert!(
        src.contains("EGL_CONTEXT_CLIENT_VERSION, 2"),
        "egl_headless.c must create a GLES 2.0 context when GLES 3.0 fails"
    );
}

#[test]
fn tvos_cast_uses_portable_c_char_buffers_for_aarch64() {
    let airplay = fs::read_to_string(repo_core_dir().join("crates/tvos-cast/src/airplay.rs"))
        .expect("read airplay.rs");
    let miracast = fs::read_to_string(repo_core_dir().join("crates/tvos-cast/src/miracast.rs"))
        .expect("read miracast.rs");
    assert!(
        !airplay.contains("[0i8;"),
        "airplay.rs must use std::ffi::c_char instead of i8 for aarch64 compatibility"
    );
    assert!(
        !miracast.contains("vec![0i8;"),
        "miracast.rs must use std::ffi::c_char instead of i8 for aarch64 compatibility"
    );
}

#[test]
fn egl_headless_surfaceless_and_es3_ctx_failure_reselect_es2_config() {
    let path = repo_core_dir().join("crates/tvos-scene/csrc/egl_headless.c");
    let src = fs::read_to_string(&path).expect("read egl_headless.c");
    assert!(
        src.contains("choose_headless_config(dpy, 1, EGL_OPENGL_ES2_BIT"),
        "surfaceless path must fall back to EGL_OPENGL_ES2_BIT before attempting pbuffer"
    );
    assert!(
        src.contains("choose_headless_config(dpy, used_surfaceless, EGL_OPENGL_ES2_BIT"),
        "ES3 eglCreateContext fallback must re-select an EGL_OPENGL_ES2_BIT config"
    );
}

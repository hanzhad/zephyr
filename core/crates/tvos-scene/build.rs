use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=csrc/egl_headless.c");
    println!("cargo:rerun-if-changed=csrc/egl_gbm_kms.c");
    println!("cargo:rerun-if-changed=csrc/jpeg_shim.c");

    let egl = pkg_config::Config::new()
        .atleast_version("1.5")
        .probe("egl")
        .expect("system EGL >= 1.5 development library (pkg-config: egl) is required");

    let gles = pkg_config::Config::new()
        .probe("glesv2")
        .expect("system GLESv2 development library (pkg-config: glesv2) is required");

    let gbm = pkg_config::Config::new()
        .probe("gbm")
        .expect("system GBM development library (pkg-config: gbm) is required");

    let libdrm = pkg_config::Config::new()
        .atleast_version("2.4.0")
        .probe("libdrm")
        .expect("system libdrm development library (pkg-config: libdrm) is required");

    let turbojpeg = pkg_config::Config::new()
        .atleast_version("2.0")
        .probe("libturbojpeg")
        .expect("system libturbojpeg development library (pkg-config: libturbojpeg) is required");

    let mut build = cc::Build::new();
    build
        .file("csrc/egl_headless.c")
        .file("csrc/egl_gbm_kms.c")
        .file("csrc/jpeg_shim.c")
        .warnings(true);

    for inc in egl
        .include_paths
        .iter()
        .chain(gles.include_paths.iter())
        .chain(gbm.include_paths.iter())
        .chain(libdrm.include_paths.iter())
        .chain(turbojpeg.include_paths.iter())
    {
        build.include(inc);
    }

    // Ensure EGL_EGLEXT_PROTOTYPES is available if needed, though we also resolve dynamically.
    build.define("EGL_EGLEXT_PROTOTYPES", None);

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR set"));
    let _ = out_dir;
    build.compile("tvos_scene_shims");
}

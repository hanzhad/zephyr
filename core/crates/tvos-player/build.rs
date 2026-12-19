fn main() {
    println!("cargo:rerun-if-changed=csrc/mpv_shim.c");
    println!("cargo:rerun-if-changed=csrc/wvdecrypter_shim.c");
    println!("cargo:rerun-if-changed=csrc/drm_plane_shim.c");

    let mpv = pkg_config::Config::new()
        .atleast_version("2.0.0")
        .probe("mpv")
        .expect("libmpv (pkg-config: mpv) must be installed");

    let libdrm = pkg_config::Config::new()
        .atleast_version("2.4.0")
        .probe("libdrm")
        .expect("libdrm (pkg-config: libdrm) must be installed");

    let mut build = cc::Build::new();
    build
        .file("csrc/mpv_shim.c")
        .file("csrc/wvdecrypter_shim.c")
        .file("csrc/drm_plane_shim.c")
        .warnings(true)
        .extra_warnings(true);

    for path in mpv.include_paths.iter().chain(libdrm.include_paths.iter()) {
        build.include(path);
    }

    build.compile("tvos_player_shims");

    // Link dl for dlopen/dlsym in wvdecrypter_shim.c
    println!("cargo:rustc-link-lib=dl");
}

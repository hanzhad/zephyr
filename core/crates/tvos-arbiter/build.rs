fn main() {
    println!("cargo:rerun-if-changed=csrc/pipewire_shim.h");
    println!("cargo:rerun-if-changed=csrc/pipewire_shim.c");

    let pw = pkg_config::Config::new()
        .atleast_version("0.3")
        .probe("libpipewire-0.3")
        .expect("libpipewire-0.3 development headers must be installed");

    let mut build = cc::Build::new();
    build
        .file("csrc/pipewire_shim.c")
        .include("csrc")
        .std("gnu11")
        .flag_if_supported("-Wall")
        .flag_if_supported("-Wextra")
        .flag_if_supported("-Wno-unused-parameter");

    for inc in &pw.include_paths {
        build.include(inc);
    }

    build.compile("tvos_pipewire_shim");
}

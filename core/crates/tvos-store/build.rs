fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    pkg_config::Config::new()
        .atleast_version("1.0.0")
        .probe("libwebp")
        .expect("libwebp development library must be installed (pkg-config libwebp)");
}

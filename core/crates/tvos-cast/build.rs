fn main() {
    let sources = [
        "csrc/airplay_raop.c",
        "csrc/miracast_mice.c",
        "csrc/moonlight_shim.c",
    ];
    let headers = [
        "csrc/airplay_raop.h",
        "csrc/miracast_mice.h",
        "csrc/moonlight_shim.h",
    ];

    for file in sources.iter().chain(headers.iter()) {
        println!("cargo:rerun-if-changed={file}");
    }

    cc::Build::new()
        .include("csrc")
        .files(sources)
        .std("c11")
        .flag_if_supported("-Wall")
        .flag_if_supported("-Wextra")
        .flag_if_supported("-Wno-unused-parameter")
        .compile("tvos_cast_shims");
}

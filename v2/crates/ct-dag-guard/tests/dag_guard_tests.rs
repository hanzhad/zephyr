//! Acceptance tests for `ct-dag-guard` (Zephyr V2 structural & DAG law enforcer).
//!
//! Required public API contract for `ct_dag_guard`:
//!
//! ```rust,ignore
//! #[derive(Debug, Clone, PartialEq, Eq)]
//! pub enum ViolationKind {
//!     SingleWrapper,
//!     PureCoreIo,
//!     ZephyrPrefix,
//!     TvBlurBan,
//!     ServiceLocatorOrDi,
//!     LayerDag,
//!     ContractHygiene,
//! }
//!
//! #[derive(Debug, Clone, PartialEq, Eq)]
//! pub struct Violation {
//!     pub kind: ViolationKind,
//!     pub unit: String,
//!     pub file: String,
//!     pub detail: String,
//! }
//!
//! pub fn check_workspace(v2_root: &std::path::Path) -> Vec<Violation>;
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ct_dag_guard::{check_workspace, Violation, ViolationKind};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "ct_dag_guard_test_{label}_{}_{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("crates")).expect("create crates dir");
        fs::create_dir_all(root.join("ui/packages")).expect("create ui/packages dir");
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nresolver = \"2\"\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\nedition = \"2021\"\nlicense = \"MIT\"\n",
        )
        .expect("write Cargo.toml");
        fs::write(
            root.join("ui/package.json"),
            "{\n  \"name\": \"ui-workspace\",\n  \"private\": true,\n  \"workspaces\": [\"packages/*\"]\n}\n",
        )
        .expect("write ui/package.json");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }

    fn write_rust_crate(&self, dir_name: &str, cargo_toml: &str, lib_rs: &str) {
        let crate_dir = self.root.join("crates").join(dir_name);
        fs::create_dir_all(crate_dir.join("src")).expect("create rust src dir");
        fs::write(crate_dir.join("Cargo.toml"), cargo_toml).expect("write crate Cargo.toml");
        fs::write(crate_dir.join("src/lib.rs"), lib_rs).expect("write crate lib.rs");
    }

    fn write_ui_package(&self, dir_name: &str, package_json: &str, rel_file: &str, content: &str) {
        let pkg_dir = self.root.join("ui/packages").join(dir_name);
        let file_path = pkg_dir.join(rel_file);
        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent).expect("create ui file parent");
        }
        fs::write(pkg_dir.join("package.json"), package_json).expect("write package.json");
        fs::write(file_path, content).expect("write ui source file");
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn crate_toml(name: &str, deps: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{deps}\n"
    )
}

fn ui_pkg_json(name: &str, deps: &str) -> String {
    format!(
        "{{\n  \"name\": \"{name}\",\n  \"version\": \"0.1.0\",\n  \"dependencies\": {{\n    {deps}\n  }}\n}}\n"
    )
}

fn assert_has_violation(violations: &[Violation], kind: ViolationKind, unit: &str, context: &str) {
    assert!(
        violations.iter().any(|v| v.kind == kind && v.unit == unit),
        "expected {kind:?} violation for unit '{unit}' ({context}), got: {violations:#?}"
    );
}

#[test]
fn real_v2_workspace_passes_with_zero_violations() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let v2_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("v2 workspace root");
    let violations = check_workspace(v2_root);
    assert!(
        violations.is_empty(),
        "expected clean v2 workspace at {}, found violations: {violations:#?}",
        v2_root.display()
    );
}

#[test]
fn single_wrapper_rejects_alsa_outside_hal_alsa() {
    let ws = TempWorkspace::new("alsa");
    ws.write_rust_crate(
        "audio-hdmi",
        &crate_toml("audio-hdmi", "alsa = \"0.9\""),
        "pub fn play() {}\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(&violations, ViolationKind::SingleWrapper, "audio-hdmi", "alsa");
}

#[test]
fn single_wrapper_rejects_zbus_outside_hal_bluetooth() {
    let ws = TempWorkspace::new("zbus");
    ws.write_rust_crate(
        "hal-wifi",
        &crate_toml("hal-wifi", "zbus = \"4\""),
        "pub fn connect() {}\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(&violations, ViolationKind::SingleWrapper, "hal-wifi", "zbus");
}

#[test]
fn single_wrapper_rejects_drm_gbm_egl_gl_outside_hal_drm_egl() {
    for dep in ["drm = \"0.12\"", "gbm = \"0.15\"", "egl = \"0.2\"", "gl = \"0.14\""] {
        let label = dep.split_whitespace().next().unwrap();
        let ws = TempWorkspace::new(&format!("gfx_{label}"));
        ws.write_rust_crate(
            "display-hdmi",
            &crate_toml("display-hdmi", dep),
            "pub fn present() {}\n",
        );
        let violations = check_workspace(ws.path());
        assert_has_violation(&violations, ViolationKind::SingleWrapper, "display-hdmi", dep);
    }
}

#[test]
fn single_wrapper_rejects_evdev_outside_hal_input() {
    let ws = TempWorkspace::new("evdev");
    ws.write_rust_crate(
        "hal-cec",
        &crate_toml("hal-cec", "evdev = \"0.12\""),
        "pub fn poll() {}\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(&violations, ViolationKind::SingleWrapper, "hal-cec", "evdev");
}

#[test]
fn single_wrapper_rejects_dev_cec_outside_hal_cec() {
    let ws = TempWorkspace::new("dev_cec");
    ws.write_rust_crate(
        "hal-input",
        &crate_toml("hal-input", ""),
        "pub const DEV: &str = \"/dev/cec0\";\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(&violations, ViolationKind::SingleWrapper, "hal-input", "/dev/cec");
}

#[test]
fn single_wrapper_rejects_netlink_and_nl80211_outside_hal_wifi() {
    let ws = TempWorkspace::new("netlink");
    ws.write_rust_crate(
        "os-runtime",
        &crate_toml("os-runtime", "netlink-sys = \"0.8\""),
        "pub fn scan() {}\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(&violations, ViolationKind::SingleWrapper, "os-runtime", "netlink");

    let ws_nl = TempWorkspace::new("nl80211");
    ws_nl.write_rust_crate(
        "os-runtime",
        &crate_toml("os-runtime", ""),
        "pub const PROTO: &str = \"nl80211\";\n",
    );
    let violations_nl = check_workspace(ws_nl.path());
    assert_has_violation(&violations_nl, ViolationKind::SingleWrapper, "os-runtime", "nl80211");
}

#[test]
fn single_wrapper_rejects_libmpv_outside_player_mpv() {
    let ws = TempWorkspace::new("libmpv");
    ws.write_rust_crate(
        "compositor",
        &crate_toml("compositor", "libmpv = \"2\""),
        "pub fn draw() {}\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(&violations, ViolationKind::SingleWrapper, "compositor", "libmpv");
}

#[test]
fn single_wrapper_rejects_rusqlite_outside_sqlite_core() {
    let ws = TempWorkspace::new("rusqlite");
    ws.write_rust_crate(
        "catalog-sqlite",
        &crate_toml("catalog-sqlite", "rusqlite = \"0.32\""),
        "pub fn query() {}\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(&violations, ViolationKind::SingleWrapper, "catalog-sqlite", "rusqlite");
}

#[test]
fn single_wrapper_rejects_reqwest_outside_http_reqwest() {
    let ws = TempWorkspace::new("reqwest");
    ws.write_rust_crate(
        "provider-sweettv",
        &crate_toml("provider-sweettv", "reqwest = \"0.12\""),
        "pub fn fetch() {}\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(&violations, ViolationKind::SingleWrapper, "provider-sweettv", "reqwest");
}

#[test]
fn single_wrapper_rejects_axum_and_ws_outside_kernel_transport_ws() {
    for dep in ["axum = \"0.7\"", "tokio-tungstenite = \"0.24\""] {
        let label = dep.split_whitespace().next().unwrap();
        let ws = TempWorkspace::new(&format!("ws_{label}"));
        ws.write_rust_crate(
            "kernel",
            &crate_toml("kernel", dep),
            "pub fn serve() {}\n",
        );
        let violations = check_workspace(ws.path());
        assert_has_violation(&violations, ViolationKind::SingleWrapper, "kernel", dep);
    }
}

#[test]
fn single_wrapper_rejects_react_reconciler_outside_ui_react_host() {
    let ws = TempWorkspace::new("react_reconciler");
    ws.write_ui_package(
        "ui-kit-tv",
        &ui_pkg_json("ui-kit-tv", "\"react-reconciler\": \"^0.29.0\""),
        "src/index.ts",
        "export const ok = true;\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(
        &violations,
        ViolationKind::SingleWrapper,
        "ui-kit-tv",
        "react-reconciler",
    );
}

#[test]
fn single_wrapper_allows_sole_owners() {
    let ws = TempWorkspace::new("sole_owners");
    ws.write_rust_crate("hal-alsa", &crate_toml("hal-alsa", "alsa = \"0.9\""), "");
    ws.write_rust_crate("hal-bluetooth", &crate_toml("hal-bluetooth", "zbus = \"4\""), "");
    ws.write_rust_crate(
        "hal-drm-egl",
        &crate_toml("hal-drm-egl", "drm = \"0.12\"\ngbm = \"0.15\"\negl = \"0.2\"\ngl = \"0.14\""),
        "",
    );
    ws.write_rust_crate("hal-input", &crate_toml("hal-input", "evdev = \"0.12\""), "");
    ws.write_rust_crate(
        "hal-cec",
        &crate_toml("hal-cec", ""),
        "pub const DEV: &str = \"/dev/cec0\";\n",
    );
    ws.write_rust_crate(
        "hal-wifi",
        &crate_toml("hal-wifi", "netlink-sys = \"0.8\""),
        "pub const PROTO: &str = \"nl80211\";\n",
    );
    ws.write_rust_crate("player-mpv", &crate_toml("player-mpv", "libmpv = \"2\""), "");
    ws.write_rust_crate("sqlite-core", &crate_toml("sqlite-core", "rusqlite = \"0.32\""), "");
    ws.write_rust_crate("http-reqwest", &crate_toml("http-reqwest", "reqwest = \"0.12\""), "");
    ws.write_rust_crate(
        "kernel-transport-ws",
        &crate_toml("kernel-transport-ws", "axum = \"0.7\"\ntokio-tungstenite = \"0.24\""),
        "",
    );
    ws.write_ui_package(
        "ui-react-host",
        &ui_pkg_json("ui-react-host", "\"react-reconciler\": \"^0.29.0\""),
        "src/index.ts",
        "export const host = true;\n",
    );

    let violations = check_workspace(ws.path());
    assert!(
        violations
            .iter()
            .all(|v| v.kind != ViolationKind::SingleWrapper),
        "sole owners must not trigger SingleWrapper violations: {violations:#?}"
    );
}

#[test]
fn pure_core_crates_reject_std_and_tokio_io() {
    let cases = [
        ("contracts", "use std::fs;\npub fn bad() { let _ = fs::read_to_string(\"a\"); }\n"),
        ("kernel-playback", "pub fn bad() { let _ = std::net::TcpStream::connect(\"127.0.0.1:80\"); }\n"),
        ("kernel-device", "pub async fn bad() { let _ = tokio::net::TcpListener::bind(\"127.0.0.1:0\").await; }\n"),
        ("kernel-health", "pub async fn bad() { let _ = tokio::fs::read(\"x\").await; }\n"),
    ];

    for (crate_name, src) in cases {
        let ws = TempWorkspace::new(&format!("pure_{crate_name}"));
        ws.write_rust_crate(crate_name, &crate_toml(crate_name, ""), src);
        let violations = check_workspace(ws.path());
        assert_has_violation(&violations, ViolationKind::PureCoreIo, crate_name, src.trim());
    }
}

#[test]
fn zephyr_prefix_rejected_in_rust_crate_and_dir() {
    let ws = TempWorkspace::new("zephyr_rust");
    ws.write_rust_crate(
        "zephyr-helper",
        &crate_toml("zephyr-helper", ""),
        "pub fn help() {}\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(&violations, ViolationKind::ZephyrPrefix, "zephyr-helper", "rust crate");
}

#[test]
fn zephyr_prefix_rejected_in_ui_package_and_dir() {
    let ws = TempWorkspace::new("zephyr_ui");
    ws.write_ui_package(
        "zephyr-widget",
        &ui_pkg_json("zephyr-widget", ""),
        "src/index.ts",
        "export const w = 1;\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(&violations, ViolationKind::ZephyrPrefix, "zephyr-widget", "ui package");
}

#[test]
fn tv_blur_ban_rejects_all_patterns_in_banned_packages() {
    let banned_packages = [
        "ui-scene-ir",
        "ui-react-host",
        "ui-kit-tv",
        "ui-screen-tv",
        "ui-simulator",
    ];
    let patterns = [
        ("backdrop-filter", "backdrop-filter: blur(8px);"),
        ("backdropFilter", "const style = { backdropFilter: 'blur(8px)' };"),
        ("filter: blur", "filter: blur(4px);"),
        ("blur(", "const fx = blur(6);"),
    ];

    for pkg in banned_packages {
        for (pat_label, snippet) in patterns {
            let ws = TempWorkspace::new(&format!("blur_{pkg}_{pat_label}"));
            ws.write_ui_package(
                pkg,
                &ui_pkg_json(pkg, ""),
                "src/style.ts",
                &format!("export const s = `{snippet}`;\n"),
            );
            let violations = check_workspace(ws.path());
            assert_has_violation(&violations, ViolationKind::TvBlurBan, pkg, pat_label);
        }
    }
}

#[test]
fn tv_blur_ban_allows_backdrop_filter_in_ui_remote_pwa() {
    let ws = TempWorkspace::new("blur_pwa_allowed");
    ws.write_ui_package(
        "ui-remote-pwa",
        &ui_pkg_json("ui-remote-pwa", ""),
        "src/style.css",
        ".glass { backdrop-filter: blur(12px); }\n",
    );
    let violations = check_workspace(ws.path());
    assert!(
        violations.iter().all(|v| v.kind != ViolationKind::TvBlurBan),
        "ui-remote-pwa must be exempt from TvBlurBan: {violations:#?}"
    );
}

#[test]
fn service_locator_rejects_oncelock_arc_dyn_outside_app() {
    let ws = TempWorkspace::new("oncelock_service_locator");
    ws.write_rust_crate(
        "kernel-router",
        &crate_toml("kernel-router", ""),
        "use std::sync::{Arc, OnceLock};\ntrait Port: Send + Sync {}\nstatic LOC: OnceLock<Arc<dyn Port>> = OnceLock::new();\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(
        &violations,
        ViolationKind::ServiceLocatorOrDi,
        "kernel-router",
        "OnceLock<Arc<dyn ...>>",
    );
}

#[test]
fn di_container_rejects_shaku_outside_app() {
    let ws = TempWorkspace::new("shaku_di");
    ws.write_rust_crate(
        "kernel",
        &crate_toml("kernel", "shaku = \"0.6\""),
        "pub fn init() {}\n",
    );
    let violations = check_workspace(ws.path());
    assert_has_violation(
        &violations,
        ViolationKind::ServiceLocatorOrDi,
        "kernel",
        "shaku",
    );
}

#[test]
fn layer_dag_allows_ui_screen_tv_to_ui_scene_ir_intra_block_edge() {
    let ws = TempWorkspace::new("intra_block_ui_edge");
    ws.write_rust_crate("ui-scene-ir", &crate_toml("ui-scene-ir", ""), "pub struct SceneOp;\n");
    ws.write_rust_crate(
        "ui-screen-tv",
        &crate_toml("ui-screen-tv", "ui-scene-ir = { path = \"../ui-scene-ir\" }"),
        "pub fn render(_: ui_scene_ir::SceneOp) {}\n",
    );
    let violations = check_workspace(ws.path());
    assert!(
        violations.iter().all(|v| v.kind != ViolationKind::LayerDag),
        "intra-block edge ui-screen-tv -> ui-scene-ir must be allowed: {violations:#?}"
    );
}

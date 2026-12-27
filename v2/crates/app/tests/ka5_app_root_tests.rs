//! Wave 4 (`KA-5`) acceptance tests for the real `app` composition root.
//!
//! Verifies:
//! - Legacy `v2/crates/app/src/remote_html.rs` is deleted and unreferenced.
//! - `v2/crates/app/Cargo.toml` wires `provider-sweettv` and `provider-youtube`.
//! - Composition root wires `KernelBuilder`, `EffectExecutor`, `DataBundle`,
//!   `OsRuntime`, `ProviderRegistry` (SweetTV + YouTube), and `WsServer` serving
//!   `ui-remote-pwa` static assets.
//! - `LiveRuntime` serves `ui-remote-pwa` assets instead of legacy embedded HTML.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use app::{build_sim_app, LiveRuntime};
use contracts::provider::ProviderId;

static NEXT_KA5_DIR_ID: AtomicU64 = AtomicU64::new(0);

fn make_temp_data_dir(label: &str) -> PathBuf {
    let id = NEXT_KA5_DIR_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "zephyr_app_ka5_{label}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn read_app_file(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn http_get_root(addr: std::net::SocketAddr) -> String {
    let mut stream = TcpStream::connect(addr).expect("connect to live server");
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("send HTTP GET /");
    let mut buf = String::new();
    stream.read_to_string(&mut buf).expect("read HTTP response");
    buf
}

#[test]
fn legacy_remote_html_rs_is_deleted_and_unreferenced() {
    let remote_html = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/remote_html.rs");
    assert!(
        !remote_html.exists(),
        "v2/crates/app/src/remote_html.rs must be deleted in KA-5"
    );

    let lib_rs = read_app_file("src/lib.rs");
    assert!(
        !lib_rs.contains("mod remote_html"),
        "app/src/lib.rs must not declare `mod remote_html`"
    );

    let live_rs = read_app_file("src/live.rs");
    assert!(
        !live_rs.contains("remote_html") && !live_rs.contains("REMOTE_HTML"),
        "app/src/live.rs must not reference legacy `remote_html` or `REMOTE_HTML`"
    );
}

#[test]
fn app_composition_root_wires_effect_executor_and_ui_remote_pwa() {
    let lib_rs = read_app_file("src/lib.rs");
    let live_rs = read_app_file("src/live.rs");
    let combined = format!("{lib_rs}\n{live_rs}");

    for required in [
        "KernelBuilder",
        "EffectExecutor",
        "DataBundle",
        "OsRuntime",
        "ProviderRegistry",
        "WsServer",
        "ui-remote-pwa",
    ] {
        assert!(
            combined.contains(required),
            "app composition root (src/lib.rs + src/live.rs) must wire `{required}`"
        );
    }
}

#[test]
fn app_cargo_declares_sweettv_and_youtube_providers() {
    let cargo_toml = read_app_file("Cargo.toml");
    assert!(
        cargo_toml.contains("provider-sweettv"),
        "v2/crates/app/Cargo.toml must depend on `provider-sweettv`"
    );
    assert!(
        cargo_toml.contains("provider-youtube"),
        "v2/crates/app/Cargo.toml must depend on `provider-youtube`"
    );
}

#[test]
fn sim_app_registers_sweettv_and_youtube_in_provider_registry() {
    let app = build_sim_app();
    let provider_ids = app.kernel().providers().list_ids();

    assert!(
        provider_ids.contains(&ProviderId("sweettv".to_owned())),
        "ProviderRegistry must register `sweettv`, found: {provider_ids:?}"
    );
    assert!(
        provider_ids.contains(&ProviderId("youtube".to_owned())),
        "ProviderRegistry must register `youtube`, found: {provider_ids:?}"
    );
}

#[test]
fn live_runtime_serves_ui_remote_pwa_instead_of_legacy_remote_html() {
    let data_dir = make_temp_data_dir("live_pwa");
    let runtime = LiveRuntime::start("127.0.0.1:0", &data_dir, None)
        .expect("LiveRuntime::start should succeed headlessly");
    let addr = runtime.local_addr().expect("local_addr should succeed");

    let response = http_get_root(addr);
    runtime.shutdown();
    let _ = fs::remove_dir_all(&data_dir);

    assert!(
        response.starts_with("HTTP/1.1 200"),
        "GET / must return 200 OK, got:\n{response}"
    );
    assert!(
        !response.contains("Focus 0 · Frames 0"),
        "GET / must not serve legacy embedded remote_html.rs footer"
    );
    assert!(
        !response.contains("const stScreen=document.getElementById('st-screen')"),
        "GET / must not serve legacy embedded remote_html.rs inline script"
    );
    assert!(
        !response.contains("backdrop-filter:blur(14px)"),
        "GET / must not serve legacy embedded remote_html.rs CSS"
    );
}

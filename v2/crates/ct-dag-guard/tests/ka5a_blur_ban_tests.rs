//! Acceptance tests for KA-5a blur ban and remote_html.rs removal.
//!
//! Covers:
//! - "app" is enforced in TV_BLUR_BANNED_PACKAGES (backdrop-filter/blur rejected).
//! - Legacy v2/crates/app/src/remote_html.rs does not exist.
//! - ui-remote-pwa remains the sole mobile-browser blur exemption.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ct_dag_guard::{check_workspace, ViolationKind};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn make_temp_workspace(label: &str) -> PathBuf {
    let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "ct_dag_guard_ka5a_{label}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("crates")).expect("create crates dir");
    fs::create_dir_all(root.join("ui/packages")).expect("create ui/packages dir");
    root
}

#[test]
fn app_crate_is_enforced_in_tv_blur_banned_packages() {
    let root = make_temp_workspace("app_blur_banned");
    let app_dir = root.join("crates/app");
    fs::create_dir_all(app_dir.join("src")).expect("create app src");
    fs::write(
        app_dir.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("write app Cargo.toml");
    fs::write(
        app_dir.join("src/lib.rs"),
        "pub const CSS: &str = \"backdrop-filter: blur(8px);\";\n",
    )
    .expect("write app lib.rs");

    let violations = check_workspace(&root);
    let _ = fs::remove_dir_all(&root);

    assert!(
        violations
            .iter()
            .any(|v| v.kind == ViolationKind::TvBlurBan && v.unit == "app"),
        "expected TvBlurBan violation for crate app, got: {violations:#?}"
    );
}

#[test]
fn remote_html_rs_is_deleted_from_app_crate() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let remote_html = manifest_dir
        .parent()
        .expect("v2/crates")
        .join("app/src/remote_html.rs");

    assert!(
        !remote_html.exists(),
        "legacy v2/crates/app/src/remote_html.rs must be deleted, found: {}",
        remote_html.display()
    );
}

#[test]
fn ui_remote_pwa_remains_exempt_from_tv_blur_ban() {
    let root = make_temp_workspace("pwa_blur_exempt");
    let pwa_dir = root.join("ui/packages/ui-remote-pwa");
    fs::create_dir_all(&pwa_dir).expect("create ui-remote-pwa dir");
    fs::write(
        pwa_dir.join("package.json"),
        "{\"name\": \"@zephyr/ui-remote-pwa\", \"version\": \"0.1.0\"}\n",
    )
    .expect("write ui-remote-pwa package.json");
    fs::write(
        pwa_dir.join("styles.css"),
        ".sheet { backdrop-filter: blur(12px); }\n",
    )
    .expect("write ui-remote-pwa styles.css");

    let violations = check_workspace(&root);
    let _ = fs::remove_dir_all(&root);

    assert!(
        !violations
            .iter()
            .any(|v| v.kind == ViolationKind::TvBlurBan && v.unit == "ui-remote-pwa"),
        "ui-remote-pwa must remain exempt from TvBlurBan, got: {violations:#?}"
    );
}

#[test]
fn real_app_crate_has_zero_tv_blur_ban_violations() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let v2_root = manifest_dir
        .parent()
        .expect("v2/crates")
        .parent()
        .expect("v2");

    let violations = check_workspace(v2_root);
    assert!(
        !violations
            .iter()
            .any(|v| v.kind == ViolationKind::TvBlurBan && v.unit == "app"),
        "real app crate must have zero TvBlurBan violations, got: {violations:#?}"
    );
}

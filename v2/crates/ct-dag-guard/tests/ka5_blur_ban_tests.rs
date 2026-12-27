//! Wave 4 (`KA-5`) structural guard tests for TV blur ban in `app`.
//!
//! Verifies:
//! - `"app"` is enforced as part of `TV_BLUR_BANNED_PACKAGES`.
//! - `backdrop-filter: blur(` and `filter: blur(` inside `crates/app/src/` are
//!   rejected with `ViolationKind::TvBlurBan`.
//! - The real `v2/crates/app` crate has zero `TvBlurBan` violations and no
//!   legacy `src/remote_html.rs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ct_dag_guard::{check_workspace, ViolationKind};

static NEXT_KA5_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn make_temp_workspace(label: &str) -> PathBuf {
    let id = NEXT_KA5_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "ct_dag_guard_ka5_{label}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("crates")).expect("create crates dir");
    fs::create_dir_all(root.join("ui/packages")).expect("create ui/packages dir");
    root
}

fn write_app_crate(root: &Path, file_name: &str, body: &str) {
    let app_src = root.join("crates/app/src");
    fs::create_dir_all(&app_src).expect("create app src dir");
    fs::write(
        root.join("crates/app/Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("write app Cargo.toml");
    fs::write(app_src.join(file_name), body).expect("write app source file");
}

#[test]
fn tv_blur_ban_rejects_backdrop_filter_in_app_crate() {
    let root = make_temp_workspace("backdrop_filter");
    write_app_crate(
        &root,
        "remote_html.rs",
        "pub const CSS: &str = \".hdr{backdrop-filter: blur(14px);}\";\n",
    );

    let violations = check_workspace(&root);
    let _ = fs::remove_dir_all(&root);

    assert!(
        violations
            .iter()
            .any(|v| v.kind == ViolationKind::TvBlurBan && v.unit == "app"),
        "expected TvBlurBan violation for backdrop-filter: blur( in app crate (\"app\" must be in TV_BLUR_BANNED_PACKAGES), got: {violations:#?}"
    );
}

#[test]
fn tv_blur_ban_rejects_filter_blur_in_app_source() {
    let root = make_temp_workspace("filter_blur");
    write_app_crate(
        &root,
        "lib.rs",
        "pub const STYLE: &str = \"filter: blur(6px);\";\n",
    );

    let violations = check_workspace(&root);
    let _ = fs::remove_dir_all(&root);

    assert!(
        violations
            .iter()
            .any(|v| v.kind == ViolationKind::TvBlurBan && v.unit == "app"),
        "expected TvBlurBan violation for filter: blur( in app crate, got: {violations:#?}"
    );
}

#[test]
fn ct_dag_guard_source_includes_app_in_tv_blur_banned_packages() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lib_rs = fs::read_to_string(manifest_dir.join("src/lib.rs"))
        .expect("read ct-dag-guard/src/lib.rs");

    let start = lib_rs
        .find("const TV_BLUR_BANNED_PACKAGES")
        .expect("TV_BLUR_BANNED_PACKAGES constant must exist");
    let rest = &lib_rs[start..];
    let end = rest
        .find("];")
        .expect("TV_BLUR_BANNED_PACKAGES array must terminate");
    let list_block = &rest[..end];

    assert!(
        list_block.contains("\"app\""),
        "TV_BLUR_BANNED_PACKAGES must include \"app\", found:\n{list_block}"
    );
}

#[test]
fn real_app_crate_has_zero_tv_blur_violations_and_no_remote_html() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let v2_root = manifest_dir
        .parent()
        .expect("v2/crates")
        .parent()
        .expect("v2");

    let remote_html_path = v2_root.join("crates/app/src/remote_html.rs");
    assert!(
        !remote_html_path.exists(),
        "legacy remote_html.rs must be deleted from v2/crates/app/src/"
    );

    let violations = check_workspace(v2_root);
    let app_blur_violations: Vec<_> = violations
        .iter()
        .filter(|v| v.kind == ViolationKind::TvBlurBan && v.unit == "app")
        .collect();
    assert!(
        app_blur_violations.is_empty(),
        "real app crate must have zero TvBlurBan violations, got: {app_blur_violations:#?}"
    );
}

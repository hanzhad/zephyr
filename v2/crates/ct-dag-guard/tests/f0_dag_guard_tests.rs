//! Wave 0 (`F0`) structural guard tests for `ct-dag-guard`.
//!
//! Verifies:
//! - Synthetic OS-block -> UI-block dependency edges are rejected as `ViolationKind::LayerDag`.
//! - Real `v2/crates/display-sim/Cargo.toml` has zero dependency on `ui-screen-tv`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ct_dag_guard::{check_workspace, ViolationKind};

static NEXT_F0_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn make_temp_workspace(label: &str) -> PathBuf {
    let id = NEXT_F0_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "ct_dag_guard_f0_{label}_{}_{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("crates")).expect("create crates dir");
    fs::create_dir_all(root.join("ui/packages")).expect("create ui/packages dir");
    root
}

#[test]
fn layer_dag_rejects_os_block_to_ui_block_edge() {
    let root = make_temp_workspace("os_to_ui");

    let ui_dir = root.join("crates/ui-screen-tv");
    fs::create_dir_all(ui_dir.join("src")).expect("create ui src");
    fs::write(
        ui_dir.join("Cargo.toml"),
        "[package]\nname = \"ui-screen-tv\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("write ui Cargo.toml");
    fs::write(ui_dir.join("src/lib.rs"), "pub struct Screen;\n").expect("write ui lib.rs");

    let os_dir = root.join("crates/display-sim");
    fs::create_dir_all(os_dir.join("src")).expect("create display-sim src");
    fs::write(
        os_dir.join("Cargo.toml"),
        "[package]\nname = \"display-sim\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dev-dependencies]\nui-screen-tv = { path = \"../ui-screen-tv\" }\n",
    )
    .expect("write display-sim Cargo.toml");
    fs::write(os_dir.join("src/lib.rs"), "pub fn sim() {}\n").expect("write display-sim lib.rs");

    let violations = check_workspace(&root);
    let _ = fs::remove_dir_all(&root);

    assert!(
        violations
            .iter()
            .any(|v| v.kind == ViolationKind::LayerDag && v.unit == "display-sim"),
        "expected LayerDag violation for OS-block -> UI-block edge display-sim -> ui-screen-tv, got: {violations:#?}"
    );
}

#[test]
fn real_display_sim_has_zero_ui_screen_tv_dependency() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let display_sim_cargo = manifest_dir
        .parent()
        .expect("v2/crates")
        .join("display-sim/Cargo.toml");
    let content = fs::read_to_string(&display_sim_cargo).expect("read display-sim/Cargo.toml");

    assert!(
        !content.contains("ui-screen-tv"),
        "display-sim/Cargo.toml must have zero dependency on ui-screen-tv, found:\n{content}"
    );
}

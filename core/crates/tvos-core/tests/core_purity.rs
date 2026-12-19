//! Canary tests enforcing Pure Core boundaries and segregated app isolation
//! (modeled after `delivery-gate/tests/test_core_purity.py`).

use std::fs;
use std::path::{Path, PathBuf};

const PURE_CORE_CRATES: &[&str] = &[
    "tvos-store",
    "tvos-player",
    "tvos-scene",
    "tvos-arbiter",
    "tvos-plugins",
    "tvos-server",
];

const FORBIDDEN_PROVIDER_SUBSTRINGS: &[&str] = &[
    "sweettv",
    "sweet_tv",
    "sweet-tv",
    "sweet_store",
    "sweetstore",
    "sweetplay",
    "sweetplayer",
    "sweet.tv",
    "youtube",
    "ytkeys",
    "hdrezka",
    "kodi",
    "netflix",
    "jellyfin",
    "plex",
];

const FORBIDDEN_KODI_SUBSTRINGS: &[&str] = &["plugin://", "kodion", "clean_kodi"];

fn workspace_root() -> PathBuf {
    // CARGO_MANIFEST_DIR is `<root>/crates/tvos-core`
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("tvos-core crate must live under <workspace>/crates/tvos-core")
        .to_path_buf()
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn collect_kodi_scan_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == "target" || n == ".git")
            {
                continue;
            }
            collect_kodi_scan_files(&path, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| matches!(ext, "rs" | "json" | "toml"))
        {
            out.push(path);
        }
    }
}

fn scan_provider_tokens(rel: &str, text: &str) -> Vec<String> {
    let lowered = text.to_lowercase();
    let mut violations = Vec::new();
    for &token in FORBIDDEN_PROVIDER_SUBSTRINGS {
        if lowered.contains(token) {
            violations.push(format!("{rel}: forbidden provider substring '{token}'"));
        }
    }
    violations
}

fn scan_kodi_tokens(rel: &str, text: &str) -> Vec<String> {
    let lowered = text.to_lowercase();
    let mut violations = Vec::new();
    for &token in FORBIDDEN_KODI_SUBSTRINGS {
        if lowered.contains(token) {
            violations.push(format!("{rel}: forbidden Kodi artifact '{token}'"));
        }
    }
    violations
}

fn scan_cargo_deps_for_prefix(rel: &str, cargo_toml: &str, forbidden_prefix: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let mut in_deps_section = false;
    for (idx, raw_line) in cargo_toml.lines().enumerate() {
        let line = raw_line.trim();
        if line.starts_with('[') {
            in_deps_section = line == "[dependencies]"
                || line == "[build-dependencies]"
                || line.ends_with(".dependencies]");
            continue;
        }
        if !in_deps_section || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, _)) = line.split_once('=') {
            let dep_name = key.trim();
            if dep_name.starts_with(forbidden_prefix) {
                violations.push(format!(
                    "{rel}:{}: forbidden dependency '{dep_name}'",
                    idx + 1
                ));
            }
        }
    }
    violations
}

#[test]
fn pure_core_crates_have_zero_provider_tokens() {
    let root = workspace_root();
    let mut violations = Vec::new();
    let mut scanned_files = 0usize;

    for &crate_name in PURE_CORE_CRATES {
        let src_dir = root.join("crates").join(crate_name).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src_dir, &mut files);
        files.sort();
        assert!(
            !files.is_empty(),
            "expected Rust sources in {}",
            src_dir.display()
        );
        for file in files {
            scanned_files += 1;
            let rel = file
                .strip_prefix(&root)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            let text = fs::read_to_string(&file).expect("read pure core source file");
            violations.extend(scan_provider_tokens(&rel, &text));
        }
    }

    assert!(scanned_files > 0);
    assert!(
        violations.is_empty(),
        "Pure Core purity violations found:\n{}",
        violations.join("\n")
    );
}

#[test]
fn pure_core_crates_never_depend_on_apps() {
    let root = workspace_root();
    let mut violations = Vec::new();

    for &crate_name in PURE_CORE_CRATES {
        let manifest = root.join("crates").join(crate_name).join("Cargo.toml");
        let rel = manifest
            .strip_prefix(&root)
            .unwrap_or(&manifest)
            .to_string_lossy()
            .replace('\\', "/");
        let text = fs::read_to_string(&manifest).expect("read core Cargo.toml");
        violations.extend(scan_cargo_deps_for_prefix(&rel, &text, "tvos-app-"));
        violations.extend(scan_cargo_deps_for_prefix(&rel, &text, "tvos-services"));
    }

    assert!(
        violations.is_empty(),
        "Pure Core Cargo.toml dependency violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn segregated_apps_never_depend_on_sibling_apps() {
    let root = workspace_root();
    let apps_dir = root.join("apps");
    assert!(
        apps_dir.is_dir(),
        "expected segregated apps directory at {}",
        apps_dir.display()
    );

    let mut app_count = 0usize;
    let mut violations = Vec::new();

    let mut entries: Vec<_> = fs::read_dir(&apps_dir)
        .expect("read apps/")
        .flatten()
        .filter(|e| e.path().is_dir())
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let manifest = entry.path().join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        app_count += 1;
        let rel = manifest
            .strip_prefix(&root)
            .unwrap_or(&manifest)
            .to_string_lossy()
            .replace('\\', "/");
        let text = fs::read_to_string(&manifest).expect("read app Cargo.toml");
        violations.extend(scan_cargo_deps_for_prefix(&rel, &text, "tvos-app-"));
    }

    assert!(
        app_count >= 4,
        "expected at least 4 segregated apps under apps/, found {app_count}"
    );
    assert!(
        violations.is_empty(),
        "Segregated app dependency violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn monolithic_tvos_services_crate_is_removed() {
    let root = workspace_root();
    let legacy = root.join("crates").join("tvos-services");
    assert!(
        !legacy.exists(),
        "monolithic crates/tvos-services must be replaced by segregated crates under apps/"
    );
}

#[test]
fn purity_canary_catches_leaks_and_bad_dependencies() {
    let token_hits = scan_provider_tokens(
        "crates/tvos-store/src/fake.rs",
        "pub struct SweetStore { pub ytkeys: bool }",
    );
    assert!(
        token_hits.iter().any(|v| v.contains("sweetstore")),
        "expected sweetstore violation, got {token_hits:?}"
    );
    assert!(
        token_hits.iter().any(|v| v.contains("ytkeys")),
        "expected ytkeys violation, got {token_hits:?}"
    );
    assert!(scan_provider_tokens("crates/tvos-store/src/clean.rs", "pub struct RamStore;").is_empty());

    let dep_hits = scan_cargo_deps_for_prefix(
        "apps/youtube/Cargo.toml",
        "[dependencies]\ntvos-protocol = { workspace = true }\ntvos-app-sweettv = { workspace = true }\n",
        "tvos-app-",
    );
    assert_eq!(dep_hits.len(), 1);
    assert!(dep_hits[0].contains("tvos-app-sweettv"));

    let kodi_hits = scan_kodi_tokens(
        "apps/youtube/src/service.rs",
        "const R: &str = \"PLUGIN://plugin.video.youtube/Kodion/search\"; clean_kodi_text();",
    );
    assert_eq!(kodi_hits.len(), 3);
    assert!(scan_kodi_tokens("apps/youtube/src/service.rs", "clean_youtube_text").is_empty());
}

#[test]
fn all_crates_and_apps_forbid_kodi_artifacts() {
    let root = workspace_root();
    let mut files = Vec::new();
    collect_kodi_scan_files(&root.join("crates"), &mut files);
    collect_kodi_scan_files(&root.join("apps"), &mut files);
    files.sort();

    let mut scanned_files = 0usize;
    let mut violations = Vec::new();

    for file in files {
        let rel = file
            .strip_prefix(&root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        if rel == "crates/tvos-core/tests/core_purity.rs" {
            continue;
        }
        scanned_files += 1;
        let text = fs::read_to_string(&file).expect("read workspace source/fixture/manifest");
        violations.extend(scan_kodi_tokens(&rel, &text));
    }

    assert!(scanned_files > 0);
    assert!(
        violations.is_empty(),
        "Kodi artifact purity violations found:\n{}",
        violations.join("\n")
    );
}

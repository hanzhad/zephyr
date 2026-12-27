//! Structural and DAG law enforcer for Zephyr V2 (`ct-dag-guard`).

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViolationKind {
    SingleWrapper,
    PureCoreIo,
    ZephyrPrefix,
    TvBlurBan,
    ServiceLocatorOrDi,
    LayerDag,
    ContractHygiene,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub kind: ViolationKind,
    pub unit: String,
    pub file: String,
    pub detail: String,
}

impl Violation {
    fn new(kind: ViolationKind, unit: &str, file: &str, detail: String) -> Self {
        Self { kind, unit: unit.to_string(), file: file.to_string(), detail }
    }
}

// (needle, prefix_match, allowed_owners, label)
const RUST_WRAPPER_DEP_RULES: &[(&str, bool, &[&str], &str)] = &[
    ("alsa", false, &["hal-alsa"], "alsa"),
    ("zbus", false, &["hal-bluetooth"], "zbus"),
    ("drm", false, &["hal-drm-egl"], "drm"),
    ("gbm", false, &["hal-drm-egl"], "gbm"),
    ("egl", false, &["hal-drm-egl", "player-mpv", "display-sim"], "egl"),
    ("gl", false, &["hal-drm-egl", "player-mpv", "display-sim"], "gl"),
    ("evdev", false, &["hal-input"], "evdev"),
    ("netlink", true, &["hal-wifi"], "netlink"),
    ("nl80211", true, &["hal-wifi"], "nl80211"),
    ("libmpv", true, &["player-mpv"], "libmpv"),
    ("rusqlite", false, &["sqlite-core"], "rusqlite"),
    ("reqwest", false, &["http-reqwest"], "reqwest"),
    ("axum", false, &["kernel-transport-ws"], "axum"),
    ("tokio-tungstenite", false, &["kernel-transport-ws"], "tokio-tungstenite"),
];

const RUST_WRAPPER_SRC_RULES: &[(&str, &[&str], &str)] = &[
    ("/dev/cec", &["hal-cec"], "/dev/cec"),
    ("nl80211", &["hal-wifi"], "nl80211"),
];

const PURE_CORE_CRATES: &[&str] = &[
    "contracts",
    "http-port",
    "kernel-ports",
    "kernel-playback",
    "kernel-device",
    "kernel-catalog",
    "kernel-health",
    "kernel-eventbus",
    "kernel-router",
    "ui-scene-ir",
];

const PURE_CORE_IO_PATTERNS: &[&str] = &["std::fs", "std::net", "tokio::net", "tokio::fs"];

const TV_BLUR_BANNED_PACKAGES: &[&str] = &[
    "app",
    "ui-scene-ir",
    "ui-react-host",
    "ui-kit-tv",
    "ui-screen-tv",
    "ui-simulator",
];

const TV_BLUR_PATTERNS: &[&str] = &["backdrop-filter", "backdropFilter", "filter: blur", "blur("];
const SKIP_DIRS: &[&str] = &["target", "node_modules", ".git", "dist"];

pub fn check_workspace(v2_root: &Path) -> Vec<Violation> {
    let mut violations = Vec::new();
    check_rust_crates(&v2_root.join("crates"), &mut violations);
    check_ui_packages(&v2_root.join("ui").join("packages"), &mut violations);
    violations
}

fn check_rust_crates(crates_dir: &Path, violations: &mut Vec<Violation>) {
    let Some(dirs) = read_sorted_subdirs(crates_dir) else {
        return;
    };
    let v2_root = crates_dir.parent().unwrap_or(crates_dir);

    for dir in dirs {
        let dir_name = file_name_str(&dir);
        let cargo_content = fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
        let pkg_name = parse_cargo_package_name(&cargo_content).unwrap_or_else(|| dir_name.clone());
        let rel_cargo = format!("crates/{dir_name}/Cargo.toml");

        if dir_name.starts_with("zephyr-") || pkg_name.starts_with("zephyr-") {
            violations.push(Violation::new(
                ViolationKind::ZephyrPrefix,
                &pkg_name,
                &rel_cargo,
                format!("forbidden 'zephyr-' prefix in crate dir '{dir_name}' or name '{pkg_name}'"),
            ));
        }

        for dep in parse_cargo_dependencies(&cargo_content) {
            for &(needle, prefix_match, allowed, label) in RUST_WRAPPER_DEP_RULES {
                let matched = if prefix_match { dep.starts_with(needle) } else { dep == needle };
                if matched && !allowed.contains(&pkg_name.as_str()) {
                    violations.push(Violation::new(
                        ViolationKind::SingleWrapper,
                        &pkg_name,
                        &rel_cargo,
                        format!("dependency '{dep}' violates single-wrapper rule for '{label}'; allowed: {allowed:?}"),
                    ));
                }
            }

            if dep == "shaku" && pkg_name != "app" {
                violations.push(Violation::new(
                    ViolationKind::ServiceLocatorOrDi,
                    &pkg_name,
                    &rel_cargo,
                    "DI container 'shaku' is forbidden outside 'app'".to_string(),
                ));
            }

            check_layer_dag_edge(&pkg_name, &dep, &rel_cargo, violations);
        }

        // Skip source-text scans for the guard crate itself (holds rule literals and fixtures).
        if pkg_name == "ct-dag-guard" {
            continue;
        }

        let is_pure_core = PURE_CORE_CRATES.contains(&pkg_name.as_str());
        let is_tv_blur_banned = TV_BLUR_BANNED_PACKAGES.contains(&pkg_name.as_str());
        for file_path in collect_files(&dir.join("src")) {
            if file_path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let Ok(content) = fs::read_to_string(&file_path) else {
                continue;
            };
            let rel_file = relative_display(v2_root, &file_path);

            for &(pattern, allowed, label) in RUST_WRAPPER_SRC_RULES {
                if content.contains(pattern) && !allowed.contains(&pkg_name.as_str()) {
                    violations.push(Violation::new(
                        ViolationKind::SingleWrapper,
                        &pkg_name,
                        &rel_file,
                        format!("forbidden reference to '{label}' outside {allowed:?}"),
                    ));
                }
            }

            if is_pure_core {
                for pat in PURE_CORE_IO_PATTERNS {
                    if content.contains(pat) {
                        violations.push(Violation::new(
                            ViolationKind::PureCoreIo,
                            &pkg_name,
                            &rel_file,
                            format!("pure-core crate must not use '{pat}'"),
                        ));
                    }
                }
            }

            if is_tv_blur_banned {
                check_tv_blur_content(&pkg_name, &rel_file, &content, violations);
            }

            if pkg_name != "app" && contains_oncelock_arc_dyn(&content) {
                violations.push(Violation::new(
                    ViolationKind::ServiceLocatorOrDi,
                    &pkg_name,
                    &rel_file,
                    "service locator 'OnceLock<Arc<dyn ...>>' is forbidden outside 'app'".to_string(),
                ));
            }
        }
    }
}

const OS_BLOCK_CRATES: &[&str] = &[
    "hal-alsa",
    "hal-bluetooth",
    "hal-drm-egl",
    "hal-wifi",
    "hal-cec",
    "hal-input",
    "audio",
    "audio-hdmi",
    "audio-jack",
    "audio-bt",
    "display",
    "display-hdmi",
    "display-sim",
    "player-mpv",
    "compositor",
    "os-runtime",
];

const UI_BLOCK_CRATES: &[&str] = &["ui-scene-ir", "ui-screen-tv"];

fn check_layer_dag_edge(from: &str, to: &str, rel_file: &str, violations: &mut Vec<Violation>) {
    // Explicitly allowed intra-block UI edge.
    if from == "ui-screen-tv" && to == "ui-scene-ir" {
        return;
    }
    if OS_BLOCK_CRATES.contains(&from) && UI_BLOCK_CRATES.contains(&to) {
        violations.push(Violation::new(
            ViolationKind::LayerDag,
            from,
            rel_file,
            format!("forbidden OS-block -> UI-block layer DAG edge '{from}' -> '{to}'"),
        ));
        return;
    }
    let forbidden = match from {
        "contracts" => !matches!(to, "serde" | "serde_json" | "thiserror" | "bytes" | "uuid"),
        "ui-scene-ir" => matches!(to, "ui-screen-tv" | "app" | "kernel" | "os-runtime"),
        _ => false,
    };
    if forbidden {
        violations.push(Violation::new(
            ViolationKind::LayerDag,
            from,
            rel_file,
            format!("forbidden layer DAG edge '{from}' -> '{to}'"),
        ));
    }
}

fn check_ui_packages(packages_dir: &Path, violations: &mut Vec<Violation>) {
    let Some(dirs) = read_sorted_subdirs(packages_dir) else {
        return;
    };
    let v2_root = packages_dir.parent().and_then(Path::parent).unwrap_or(packages_dir);

    for dir in dirs {
        let dir_name = file_name_str(&dir);
        let pkg_json = fs::read_to_string(dir.join("package.json")).unwrap_or_default();
        let pkg_name = parse_json_name(&pkg_json).unwrap_or_else(|| dir_name.clone());
        let rel_pkg = format!("ui/packages/{dir_name}/package.json");

        if dir_name.starts_with("zephyr-") || pkg_name.starts_with("zephyr-") {
            violations.push(Violation::new(
                ViolationKind::ZephyrPrefix,
                &pkg_name,
                &rel_pkg,
                format!("forbidden 'zephyr-' prefix in UI package dir '{dir_name}' or name '{pkg_name}'"),
            ));
        }

        if pkg_name != "ui-react-host" && json_has_dependency(&pkg_json, "react-reconciler") {
            violations.push(Violation::new(
                ViolationKind::SingleWrapper,
                &pkg_name,
                &rel_pkg,
                "dependency 'react-reconciler' is allowed only in 'ui-react-host'".to_string(),
            ));
        }

        if TV_BLUR_BANNED_PACKAGES.contains(&pkg_name.as_str()) {
            for file_path in collect_files(&dir) {
                let ext = file_path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if !matches!(ext, "ts" | "tsx" | "js" | "jsx" | "css" | "scss" | "rs") {
                    continue;
                }
                let Ok(content) = fs::read_to_string(&file_path) else {
                    continue;
                };
                let rel_file = relative_display(v2_root, &file_path);
                check_tv_blur_content(&pkg_name, &rel_file, &content, violations);
            }
        }
    }
}

fn contains_oncelock_arc_dyn(content: &str) -> bool {
    let compact: String = content.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains("OnceLock<Arc<dyn")
}

fn parse_cargo_package_name(content: &str) -> Option<String> {
    let mut in_package = false;
    for raw in content.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_package = line == "[package]";
            continue;
        }
        if in_package {
            if let Some(val) = line.strip_prefix("name").and_then(|r| r.trim_start().strip_prefix('=')) {
                let trimmed = val.trim().trim_matches('"').trim_matches('\'');
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

fn check_tv_blur_content(unit: &str, rel_file: &str, content: &str, violations: &mut Vec<Violation>) {
    for pat in TV_BLUR_PATTERNS {
        if content.contains(pat) {
            violations.push(Violation::new(
                ViolationKind::TvBlurBan,
                unit,
                rel_file,
                format!("[gpu/blur] forbidden pattern '{pat}' in TV package"),
            ));
        }
    }
}

enum DepSection {
    None,
    Table,
    SubTable { fallback: String, pkg: Option<String> },
}

fn parse_cargo_dependencies(content: &str) -> Vec<String> {
    let mut deps = Vec::new();
    let mut section = DepSection::None;
    for raw in content.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush_dep_section(&mut section, &mut deps);
            section = parse_dep_header(&line[1..line.len() - 1]);
            continue;
        }
        let Some((key, rhs)) = line.split_once('=') else {
            continue;
        };
        match &mut section {
            DepSection::None => {}
            DepSection::Table => {
                let key_trim = key.trim();
                if let Some(real_pkg) = parse_inline_package_alias(rhs) {
                    deps.push(real_pkg);
                } else if key_trim.ends_with(".package") {
                    let pkg = unquote(rhs);
                    if !pkg.is_empty() {
                        deps.push(pkg.to_string());
                    }
                } else {
                    let dep = unquote(key_trim.split('.').next().unwrap_or(""));
                    if !dep.is_empty() {
                        deps.push(dep.to_string());
                    }
                }
            }
            DepSection::SubTable { pkg, .. } => {
                if unquote(key) == "package" {
                    let real_pkg = unquote(rhs);
                    if !real_pkg.is_empty() {
                        *pkg = Some(real_pkg.to_string());
                    }
                }
            }
        }
    }
    flush_dep_section(&mut section, &mut deps);
    deps
}

fn flush_dep_section(section: &mut DepSection, deps: &mut Vec<String>) {
    if let DepSection::SubTable { fallback, pkg } = std::mem::replace(section, DepSection::None) {
        deps.push(pkg.unwrap_or(fallback));
    }
}

fn parse_dep_header(header: &str) -> DepSection {
    let rest = if let Some(after_target) = header.strip_prefix("target.") {
        let after_spec = if let Some(q) = after_target.chars().next().filter(|&c| c == '\'' || c == '"') {
            after_target[1..].find(q).map(|i| &after_target[i + 2..])
        } else {
            after_target.find('.').map(|i| &after_target[i..])
        };
        let Some(tail) = after_spec.and_then(|s| s.strip_prefix('.')) else {
            return DepSection::None;
        };
        tail
    } else {
        header
    };
    for prefix in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if rest == prefix {
            return DepSection::Table;
        }
        if let Some(sub) = rest.strip_prefix(prefix).and_then(|s| s.strip_prefix('.')) {
            let name = unquote(sub.split('.').next().unwrap_or(""));
            if !name.is_empty() {
                return DepSection::SubTable { fallback: name.to_string(), pkg: None };
            }
        }
    }
    DepSection::None
}

fn parse_inline_package_alias(rhs: &str) -> Option<String> {
    let inner = rhs.trim().strip_prefix('{')?.strip_suffix('}')?;
    for part in inner.split(',') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        if unquote(k) == "package" {
            let pkg = unquote(v);
            if !pkg.is_empty() {
                return Some(pkg.to_string());
            }
        }
    }
    None
}

fn unquote(s: &str) -> &str {
    let t = s.trim();
    if t.len() >= 2 && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\''))) {
        &t[1..t.len() - 1]
    } else {
        t
    }
}

fn parse_json_name(json: &str) -> Option<String> {
    let marker = "\"name\"";
    let rest = json[json.find(marker)? + marker.len()..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string())
}

fn json_has_dependency(json: &str, dep: &str) -> bool {
    let needle = format!("\"{dep}\"");
    for section in ["\"dependencies\"", "\"devDependencies\"", "\"peerDependencies\"", "\"optionalDependencies\""] {
        let mut offset = 0;
        while let Some(pos) = json[offset..].find(section) {
            let abs = offset + pos + section.len();
            offset = abs;
            let Some(block_start) = json[abs..].trim_start().strip_prefix(':').map(str::trim_start).and_then(|s| s.strip_prefix('{')) else {
                continue;
            };
            if let Some(block_end) = block_start.find('}') {
                if block_start[..block_end].contains(&needle) {
                    return true;
                }
            }
        }
    }
    false
}

fn read_sorted_subdirs(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(dir).ok()?.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    Some(dirs)
}

fn collect_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if !SKIP_DIRS.contains(&file_name_str(&path).as_str()) {
                out.extend(collect_files(&path));
            }
        } else if path.is_file() {
            out.push(path);
        }
    }
    out
}

fn file_name_str(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

fn relative_display(base: &Path, path: &Path) -> String {
    path.strip_prefix(base).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn make_temp_v2(label: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ct_dag_guard_unit_{label}_{}_{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("crates")).unwrap();
        dir
    }

    fn write_crate(v2: &Path, name: &str, cargo_toml: &str, lib_rs: &str) {
        let src = v2.join("crates").join(name).join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(v2.join("crates").join(name).join("Cargo.toml"), cargo_toml).unwrap();
        fs::write(src.join("lib.rs"), lib_rs).unwrap();
    }

    #[test]
    fn parses_target_subtable_and_renamed_dependencies() {
        let v2 = make_temp_v2("deps");
        write_crate(&v2, "target-dev", "[package]\nname = \"target-dev\"\n[target.'cfg(unix)'.dev-dependencies]\nalsa = \"0.9\"\n", "");
        write_crate(&v2, "target-build", "[package]\nname = \"target-build\"\n[target.'cfg(unix)'.build-dependencies]\nalsa = \"0.9\"\n", "");
        write_crate(&v2, "subtable-dep", "[package]\nname = \"subtable-dep\"\n[dependencies.alsa]\nversion = \"0.9\"\n", "");
        write_crate(&v2, "inline-alias", "[package]\nname = \"inline-alias\"\n[dependencies]\naudio_backend = { package = \"alsa\", version = \"0.9\", features = [\"a\", \"b\"] }\n", "");
        write_crate(&v2, "subtable-alias", "[package]\nname = \"subtable-alias\"\n[target.'cfg(unix)'.dependencies.audio_backend]\npackage = \"alsa\"\nversion = \"0.9\"\n", "");

        let violations = check_workspace(&v2);
        let _ = fs::remove_dir_all(&v2);
        for unit in ["target-dev", "target-build", "subtable-dep", "inline-alias", "subtable-alias"] {
            assert!(
                violations.iter().any(|v| v.kind == ViolationKind::SingleWrapper && v.unit == unit),
                "expected SingleWrapper for {unit}, got {violations:?}"
            );
        }
    }

    #[test]
    fn enforces_pure_core_io_on_catalog_and_eventbus() {
        let v2 = make_temp_v2("pure_core");
        for name in ["kernel-catalog", "kernel-eventbus"] {
            write_crate(
                &v2,
                name,
                &format!("[package]\nname = \"{name}\"\n"),
                "pub fn bad() { let _ = std::fs::read_to_string(\"x\"); }",
            );
        }
        let violations = check_workspace(&v2);
        let _ = fs::remove_dir_all(&v2);
        for unit in ["kernel-catalog", "kernel-eventbus"] {
            assert!(
                violations.iter().any(|v| v.kind == ViolationKind::PureCoreIo && v.unit == unit),
                "expected PureCoreIo for {unit}, got {violations:?}"
            );
        }
    }

    #[test]
    fn enforces_tv_blur_ban_on_rust_ui_crates() {
        let v2 = make_temp_v2("rust_blur");
        for name in ["ui-scene-ir", "ui-screen-tv"] {
            write_crate(
                &v2,
                name,
                &format!("[package]\nname = \"{name}\"\n"),
                "pub const CSS: &str = \"backdrop-filter: blur(8px);\";",
            );
        }
        let violations = check_workspace(&v2);
        let _ = fs::remove_dir_all(&v2);
        for unit in ["ui-scene-ir", "ui-screen-tv"] {
            assert!(
                violations.iter().any(|v| v.kind == ViolationKind::TvBlurBan && v.unit == unit),
                "expected TvBlurBan for {unit}, got {violations:?}"
            );
        }
    }
}

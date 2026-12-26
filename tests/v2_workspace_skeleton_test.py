import json
import pathlib
import subprocess
import tomllib
import unittest

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
V2_ROOT = REPO_ROOT / "v2"
V2_CARGO_TOML = V2_ROOT / "Cargo.toml"
V2_CARGO_LOCK = V2_ROOT / "Cargo.lock"
V2_UI_ROOT = V2_ROOT / "ui"
V2_UI_PACKAGE_JSON = V2_UI_ROOT / "package.json"
V2_UI_PACKAGE_LOCK = V2_UI_ROOT / "package-lock.json"

L0_CRATES = (
    "contracts",
    "http-port",
    "http-reqwest",
)

OS_CRATES = (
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
)

DATA_CRATES = (
    "sqlite-core",
    "search",
    "catalog",
    "catalog-sqlite",
    "userstate",
    "userstate-sqlite",
    "vault",
    "vault-encfs",
    "vault-ram",
    "blob-cache",
    "blob-disk",
    "imgdec",
    "imgdec-cpu",
    "asset-pipeline",
    "data-bundle",
)

PROVIDER_CRATES = (
    "provider-auth",
    "provider-stream",
    "provider-registry",
    "provider-sweettv",
    "provider-youtube",
    "provider-mock",
    "provider-testkit",
)

KERNEL_CRATES = (
    "kernel-ports",
    "kernel-playback",
    "kernel-device",
    "kernel-catalog",
    "kernel-health",
    "kernel-eventbus",
    "kernel-router",
    "kernel",
    "kernel-transport-inproc",
    "kernel-transport-ws",
)

UI_RUST_CRATES = (
    "ui-scene-ir",
    "ui-screen-tv",
)

BIN_CRATES = ("app",)

CONTRACT_TEST_CRATES = (
    "ct-dag-guard",
    "ct-kernel-os",
    "ct-kernel-providers",
    "ct-kernel-data",
    "ct-kernel-ui",
    "ct-screen-os-assets",
)

EXPECTED_RUST_CRATES = (
    L0_CRATES
    + OS_CRATES
    + DATA_CRATES
    + PROVIDER_CRATES
    + KERNEL_CRATES
    + UI_RUST_CRATES
    + BIN_CRATES
    + CONTRACT_TEST_CRATES
)

EXPECTED_UI_PACKAGES = (
    "contracts-ts",
    "ui-ports",
    "ui-tokens",
    "ui-focus",
    "ui-kernel-client",
    "ui-viewmodels",
    "ui-scene-ir",
    "ui-react-host",
    "ui-kit-tv",
    "ui-screen-tv",
    "ui-remote-pwa",
    "ui-simulator",
)

IGNORED_DIRS = frozenset({"node_modules", "target", ".git"})


def _load_toml(path: pathlib.Path) -> dict:
    with path.open("rb") as handle:
        return tomllib.load(handle)


def _load_json(path: pathlib.Path) -> dict:
    with path.open("r", encoding="utf-8") as handle:
        return json.load(handle)


def _expand_rust_members(cargo_toml: pathlib.Path) -> dict[str, pathlib.Path]:
    data = _load_toml(cargo_toml)
    workspace = data.get("workspace")
    if not isinstance(workspace, dict):
        raise AssertionError("v2/Cargo.toml must contain a [workspace] table")
    members = workspace.get("members")
    if not isinstance(members, list) or not members:
        raise AssertionError("v2/Cargo.toml [workspace].members must be a non-empty list")

    root = cargo_toml.parent
    resolved: dict[str, pathlib.Path] = {}
    for pattern in members:
        for match in sorted(root.glob(pattern)):
            if not match.is_dir():
                continue
            member_toml = match / "Cargo.toml"
            if not member_toml.is_file():
                continue
            member_data = _load_toml(member_toml)
            pkg = member_data.get("package")
            if isinstance(pkg, dict) and isinstance(pkg.get("name"), str):
                resolved[pkg["name"]] = match
    return resolved


def _extract_workspace_patterns(package_json: pathlib.Path) -> list[str]:
    data = _load_json(package_json)
    workspaces = data.get("workspaces")
    if isinstance(workspaces, list):
        return [str(item) for item in workspaces]
    if isinstance(workspaces, dict) and isinstance(workspaces.get("packages"), list):
        return [str(item) for item in workspaces["packages"]]
    raise AssertionError("v2/ui/package.json must define a non-empty workspaces field")


def _expand_ui_workspaces(package_json: pathlib.Path) -> dict[str, pathlib.Path]:
    patterns = _extract_workspace_patterns(package_json)
    if not patterns:
        raise AssertionError("v2/ui/package.json workspaces must not be empty")

    root = package_json.parent
    resolved: dict[str, pathlib.Path] = {}
    for pattern in patterns:
        for match in sorted(root.glob(pattern)):
            if not match.is_dir() or match.name in IGNORED_DIRS:
                continue
            if (match / "package.json").is_file():
                resolved[match.name] = match
    return resolved


class TestV2WorkspaceSkeleton(unittest.TestCase):
    def test_expected_catalog_counts(self) -> None:
        self.assertEqual(len(EXPECTED_RUST_CRATES), 60)
        self.assertEqual(len(set(EXPECTED_RUST_CRATES)), 60)
        self.assertEqual(len(EXPECTED_UI_PACKAGES), 12)
        self.assertEqual(len(set(EXPECTED_UI_PACKAGES)), 12)

    def test_root_manifests_and_lockfiles_exist(self) -> None:
        for path in (
            V2_CARGO_TOML,
            V2_CARGO_LOCK,
            V2_UI_PACKAGE_JSON,
            V2_UI_PACKAGE_LOCK,
        ):
            self.assertTrue(path.is_file(), f"Missing required file: {path}")

    def test_rust_workspace_members_and_entry_points(self) -> None:
        self.assertTrue(V2_CARGO_TOML.is_file(), "v2/Cargo.toml must exist")
        members = _expand_rust_members(V2_CARGO_TOML)

        missing_members = [name for name in EXPECTED_RUST_CRATES if name not in members]
        self.assertEqual(
            missing_members,
            [],
            f"Missing Rust crates from v2/Cargo.toml [workspace].members: {missing_members}",
        )

        for crate in EXPECTED_RUST_CRATES:
            crate_dir = members[crate]
            self.assertTrue(
                (crate_dir / "Cargo.toml").is_file(),
                f"Missing Cargo.toml for crate {crate} at {crate_dir}",
            )
            expected_entry = "src/main.rs" if crate in BIN_CRATES else "src/lib.rs"
            self.assertTrue(
                (crate_dir / expected_entry).is_file(),
                f"Missing {expected_entry} for crate {crate} at {crate_dir}",
            )

    def test_ui_workspace_packages_and_entry_points(self) -> None:
        self.assertTrue(V2_UI_PACKAGE_JSON.is_file(), "v2/ui/package.json must exist")
        packages = _expand_ui_workspaces(V2_UI_PACKAGE_JSON)

        missing_packages = [name for name in EXPECTED_UI_PACKAGES if name not in packages]
        self.assertEqual(
            missing_packages,
            [],
            f"Missing UI workspace packages from v2/ui/package.json workspaces: {missing_packages}",
        )

        for pkg in EXPECTED_UI_PACKAGES:
            pkg_dir = packages[pkg]
            pkg_json_path = pkg_dir / "package.json"
            self.assertTrue(pkg_json_path.is_file(), f"Missing package.json for {pkg}")
            pkg_data = _load_json(pkg_json_path)
            declared_name = pkg_data.get("name", "")
            self.assertTrue(
                isinstance(declared_name, str) and declared_name != "",
                f"Missing package name in {pkg_json_path}",
            )
            self.assertTrue(
                (pkg_dir / "src" / "index.ts").is_file(),
                f"Missing src/index.ts for UI package {pkg} at {pkg_dir}",
            )

    def test_no_zephyr_prefix_under_v2(self) -> None:
        self.assertTrue(V2_ROOT.is_dir(), "v2/ directory must exist")
        violations: list[str] = []

        for path in sorted(V2_ROOT.rglob("*")):
            if any(part in IGNORED_DIRS for part in path.relative_to(V2_ROOT).parts):
                continue
            if path.is_dir() and path.name.startswith("zephyr-"):
                violations.append(f"dir:{path.relative_to(REPO_ROOT)}")
            elif path.name == "Cargo.toml":
                data = _load_toml(path)
                pkg = data.get("package")
                if isinstance(pkg, dict):
                    name = pkg.get("name", "")
                    if isinstance(name, str) and name.startswith("zephyr-"):
                        violations.append(f"cargo:{name} ({path.relative_to(REPO_ROOT)})")
            elif path.name == "package.json":
                data = _load_json(path)
                name = data.get("name", "")
                if isinstance(name, str):
                    unscoped = name.split("/", 1)[-1]
                    if name.startswith("zephyr-") or unscoped.startswith("zephyr-"):
                        violations.append(f"npm:{name} ({path.relative_to(REPO_ROOT)})")

        self.assertEqual(
            violations,
            [],
            f"Forbidden 'zephyr-' prefix found under v2/: {violations}",
        )

    def test_cargo_check_workspace_succeeds(self) -> None:
        self.assertTrue(V2_CARGO_TOML.is_file(), "v2/Cargo.toml must exist")
        result = subprocess.run(
            ["cargo", "check", "--manifest-path", str(V2_CARGO_TOML), "--workspace"],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(
            result.returncode,
            0,
            f"cargo check failed (exit {result.returncode}):\nSTDOUT:\n{result.stdout}\nSTDERR:\n{result.stderr}",
        )


if __name__ == "__main__":
    unittest.main()
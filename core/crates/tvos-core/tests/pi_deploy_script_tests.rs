use std::path::PathBuf;
use std::process::{Command, Output};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("core dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn deploy_script_path() -> PathBuf {
    repo_root().join("device/deploy-pi.sh")
}

fn run_deploy(args: &[&str]) -> Output {
    Command::new("bash")
        .arg(deploy_script_path())
        .args(args)
        .current_dir(repo_root())
        .output()
        .expect("execute device/deploy-pi.sh")
}

#[test]
fn deploy_script_passes_bash_syntax_check() {
    let script = deploy_script_path();
    assert!(
        script.is_file(),
        "expected deploy script at {}",
        script.display()
    );
    let out = Command::new("bash")
        .arg("-n")
        .arg(&script)
        .output()
        .expect("run bash -n");
    assert!(
        out.status.success(),
        "bash -n failed: status={:?}, stderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn help_flag_exits_zero_and_lists_supported_options() {
    let out = run_deploy(&["--help"]);
    assert!(
        out.status.success(),
        "--help should exit 0, got {:?}, stderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for option in [
        "--host",
        "--mode",
        "--provision",
        "--pin",
        "--drm-device",
        "--dry-run",
    ] {
        assert!(
            stdout.contains(option),
            "--help output missing {option}: {stdout}"
        );
    }
}

#[test]
fn dry_run_native_pi_prints_build_sync_install_systemd_and_health_steps() {
    let out = run_deploy(&["--dry-run", "--host", "pi@192.168.1.50"]);
    assert!(
        out.status.success(),
        "--dry-run should exit 0 without SSH, got {:?}, stderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for expected in [
        "npm ci",
        "npm run build",
        "rsync",
        "cargo build --release",
        "tvos-core",
        "tv-shell.js",
        "phone-remote",
        "tvos-core.service",
        "sudoers-tvos",
        "wifi-fallback.sh",
        "ota-update.sh",
        "systemctl",
        "http://192.168.1.50:8080/health",
    ] {
        assert!(
            stdout.contains(expected),
            "--dry-run output missing expected step `{expected}`:\n{stdout}"
        );
    }
}

#[test]
fn dry_run_cross_mode_with_provision_pin_and_drm_device_prints_overrides() {
    let out = run_deploy(&[
        "--dry-run",
        "--host",
        "pi@192.168.1.50",
        "--mode",
        "cross",
        "--provision",
        "--pin",
        "4829",
        "--drm-device",
        "/dev/dri/card1",
    ]);
    assert!(
        out.status.success(),
        "--dry-run with optional flags should exit 0, got {:?}, stderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for expected in [
        "pi3b-setup.sh",
        "ZEPHYR_LAN_PIN=4829",
        "/dev/dri/card1",
        "aarch64-unknown-linux-gnu",
    ] {
        assert!(
            stdout.contains(expected),
            "--dry-run cross/provision output missing `{expected}`:\n{stdout}"
        );
    }
}

#[test]
fn missing_host_fails_with_nonzero_exit_code() {
    let out = run_deploy(&["--dry-run"]);
    assert!(
        !out.status.success(),
        "missing --host must fail with non-zero exit code"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("--host"),
        "stderr should mention missing --host: {stderr}"
    );
}

#[test]
fn invalid_mode_and_pin_fail_with_nonzero_exit_code() {
    let bad_mode = run_deploy(&["--dry-run", "--host", "pi@192.168.1.50", "--mode", "bogus"]);
    assert!(
        !bad_mode.status.success(),
        "invalid --mode must fail with non-zero exit code"
    );
    let mode_err = String::from_utf8_lossy(&bad_mode.stderr);
    assert!(
        mode_err.contains("--mode"),
        "stderr should mention invalid --mode: {mode_err}"
    );

    let bad_pin = run_deploy(&["--dry-run", "--host", "pi@192.168.1.50", "--pin", "abc"]);
    assert!(
        !bad_pin.status.success(),
        "non-numeric --pin must fail with non-zero exit code"
    );
    let pin_err = String::from_utf8_lossy(&bad_pin.stderr);
    assert!(
        pin_err.contains("--pin"),
        "stderr should mention invalid --pin: {pin_err}"
    );
}

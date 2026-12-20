use std::process::Command;

const TVOS_CORE_BIN: &str = env!("CARGO_BIN_EXE_tvos-core");

#[test]
fn cli_help_exits_zero_and_lists_expected_flags() {
    let out = Command::new(TVOS_CORE_BIN)
        .arg("--help")
        .output()
        .expect("spawn tvos-core --help");
    assert!(
        out.status.success(),
        "expected exit 0 for --help, got {:?}, stderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for flag in [
        "--headless",
        "--bind",
        "--tv-shell",
        "--remote-dist",
        "--data-dir",
        "--ram-cap-mb",
        "--smoke-e2e",
    ] {
        assert!(
            stdout.contains(flag),
            "--help output missing expected flag {flag}: {stdout}"
        );
    }
}

#[test]
fn cli_rejects_unknown_flag_and_invalid_numeric_arg() {
    let unknown = Command::new(TVOS_CORE_BIN)
        .arg("--nonexistent-flag")
        .output()
        .expect("spawn tvos-core --nonexistent-flag");
    assert_eq!(
        unknown.status.code(),
        Some(2),
        "unknown flag should fail clap argument parsing with code 2"
    );
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(
        stderr.contains("--nonexistent-flag"),
        "stderr should mention offending flag: {stderr}"
    );

    let bad_ram = Command::new(TVOS_CORE_BIN)
        .args(["--ram-cap-mb", "not-a-number"])
        .output()
        .expect("spawn tvos-core --ram-cap-mb not-a-number");
    assert_eq!(
        bad_ram.status.code(),
        Some(2),
        "non-numeric --ram-cap-mb should fail clap argument parsing with code 2"
    );
}

#[test]
fn cli_rejects_missing_flag_value_with_exit_code_2() {
    let out = Command::new(TVOS_CORE_BIN)
        .arg("--bind")
        .output()
        .expect("spawn tvos-core --bind without value");
    assert_eq!(
        out.status.code(),
        Some(2),
        "--bind without a value should fail clap argument parsing with code 2"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("--bind"),
        "stderr should mention --bind: {stderr}"
    );
}

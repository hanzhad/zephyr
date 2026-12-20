use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TVOS_CORE_BIN: &str = env!("CARGO_BIN_EXE_tvos-core");

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("core dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn free_local_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

fn wait_poll_interval(dur: Duration) {
    let pair = (std::sync::Mutex::new(false), std::sync::Condvar::new());
    let guard = pair.0.lock().expect("poll mutex");
    let _ = pair.1.wait_timeout(guard, dur);
}

fn wait_for_health(port: u16, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let req = format!(
                "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
            );
            if stream.write_all(req.as_bytes()).is_ok() {
                let mut resp = String::new();
                if stream.read_to_string(&mut resp).is_ok() && resp.starts_with("HTTP/1.1 200") {
                    return true;
                }
            }
        }
        wait_poll_interval(Duration::from_millis(50));
    }
    false
}

#[cfg(unix)]
#[test]
fn sigterm_triggers_graceful_exit_zero_and_wal_checkpoint() {
    let data_dir = unique_temp_dir("zephyr-sigterm");
    let port = free_local_port();
    let bind = format!("127.0.0.1:{port}");

    let mut child = Command::new(TVOS_CORE_BIN)
        .args([
            "--headless",
            "--bind",
            &bind,
            "--data-dir",
            data_dir.to_str().expect("utf-8 temp dir"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn tvos-core daemon");

    let ready = wait_for_health(port, Duration::from_secs(10));
    if !ready {
        let _ = child.kill();
        let out = child.wait_with_output().expect("collect output");
        let _ = fs::remove_dir_all(&data_dir);
        panic!(
            "tvos-core did not become healthy on {bind}; stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let pid = child.id().to_string();
    let kill_status = Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .expect("send SIGTERM");
    assert!(kill_status.success(), "kill -TERM should succeed");

    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(st) = child.try_wait().expect("poll child exit") {
            break st;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_dir_all(&data_dir);
            panic!("tvos-core did not exit within 10s after SIGTERM");
        }
        wait_poll_interval(Duration::from_millis(50));
    };

    assert_eq!(
        status.code(),
        Some(0),
        "expected graceful exit code 0 on SIGTERM, got {status:?}"
    );

    let state_db = data_dir.join("state.db");
    assert!(
        state_db.exists(),
        "expected state.db in data_dir after daemon startup"
    );

    for wal_name in ["state.db-wal", "quick_resume.db-wal"] {
        let wal_path = data_dir.join(wal_name);
        if wal_path.exists() {
            let wal_len = fs::metadata(&wal_path).expect("wal metadata").len();
            assert_eq!(
                wal_len, 0,
                "expected {wal_name} to be checkpointed to 0 bytes on graceful shutdown"
            );
        }
    }

    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn release_profile_and_arm_cargo_config_match_pi3b_targets() {
    let root = repo_root();

    let cargo_toml =
        fs::read_to_string(root.join("core/Cargo.toml")).expect("read core/Cargo.toml");
    assert!(
        cargo_toml.contains("[profile.release]"),
        "core/Cargo.toml must define [profile.release]"
    );
    let release_section = cargo_toml
        .split("[profile.release]")
        .nth(1)
        .expect("release section");
    for required in [
        "lto = \"thin\"",
        "codegen-units = 1",
        "strip = true",
        "panic = \"abort\"",
    ] {
        assert!(
            release_section.contains(required),
            "[profile.release] missing {required}"
        );
    }
    assert!(
        release_section.contains("opt-level = \"z\"") || release_section.contains("opt-level = 3"),
        "[profile.release] must set opt-level to \"z\" or 3"
    );

    let cargo_config = fs::read_to_string(root.join("core/.cargo/config.toml"))
        .expect("read core/.cargo/config.toml");
    for required in [
        "[target.aarch64-unknown-linux-gnu]",
        "linker = \"aarch64-linux-gnu-gcc\"",
        "[target.armv7-unknown-linux-gnueabihf]",
        "linker = \"arm-linux-gnueabihf-gcc\"",
    ] {
        assert!(
            cargo_config.contains(required),
            "core/.cargo/config.toml missing {required}"
        );
    }
}

#[test]
fn systemd_unit_and_bundle_script_contain_required_pi3b_directives() {
    let root = repo_root();

    let service = fs::read_to_string(root.join("device/tvos-core.service"))
        .expect("read device/tvos-core.service");
    for required in [
        "PAMName=",
        "Restart=on-failure",
        "TTYPath=/dev/tty1",
        "KillSignal=SIGTERM",
        "ExecStart=",
    ] {
        assert!(
            service.contains(required),
            "device/tvos-core.service missing {required}"
        );
    }

    let bundle_script = fs::read_to_string(root.join("device/package-bundle.sh"))
        .expect("read device/package-bundle.sh");
    for required in [
        "tvos-core",
        "client/apps/tv-shell/dist/tv-shell.js",
        "client/apps/phone-remote/dist",
    ] {
        assert!(
            bundle_script.contains(required),
            "device/package-bundle.sh missing {required}"
        );
    }

    let readme =
        fs::read_to_string(root.join("device/README.md")).expect("read device/README.md");
    for required in [
        "aarch64-unknown-linux-gnu",
        "armv7-unknown-linux-gnueabihf",
        "PKG_CONFIG_SYSROOT_DIR",
    ] {
        assert!(
            readme.contains(required),
            "device/README.md missing {required}"
        );
    }
}

#[test]
fn provisioning_files_configure_kms_zram_journald_uinput_and_pipewire() {
    let root = repo_root();

    let config_txt = fs::read_to_string(root.join("provisioning/config.txt"))
        .expect("read provisioning/config.txt");
    assert!(
        config_txt.contains("vc4-kms-v3d,cma-256"),
        "provisioning/config.txt must configure vc4-kms-v3d,cma-256"
    );

    let zram_conf = fs::read_to_string(root.join("provisioning/zram.conf"))
        .expect("read provisioning/zram.conf");
    assert!(
        zram_conf.contains("384"),
        "provisioning/zram.conf must configure 384M zram"
    );

    let journald_conf = fs::read_to_string(root.join("provisioning/journald.conf"))
        .expect("read provisioning/journald.conf");
    assert!(
        journald_conf.contains("Storage=volatile"),
        "provisioning/journald.conf must configure Storage=volatile"
    );

    let uinput_rules = fs::read_to_string(root.join("provisioning/99-uinput.rules"))
        .expect("read provisioning/99-uinput.rules");
    assert!(
        uinput_rules.contains("uinput"),
        "provisioning/99-uinput.rules must configure uinput permissions"
    );

    let setup_sh = fs::read_to_string(root.join("provisioning/pi3b-setup.sh"))
        .expect("read provisioning/pi3b-setup.sh");
    for required in ["pipewire", "wireplumber", "99-uinput.rules", "zram", "journald"] {
        assert!(
            setup_sh.contains(required),
            "provisioning/pi3b-setup.sh missing {required}"
        );
    }
}

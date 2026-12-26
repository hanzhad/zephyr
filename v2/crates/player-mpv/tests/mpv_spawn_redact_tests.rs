#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use player_mpv::{redact_mpv_log_line, LinuxMpvDriver, MpvDriver, MpvError};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "mpv-l3-{tag}-{}-{id}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Ensures a spawned stub process is cleaned up if a test panics before normal teardown.
struct PidCleanupGuard {
    pid_file: PathBuf,
}

impl Drop for PidCleanupGuard {
    fn drop(&mut self) {
        if let Some(pid) = read_pid(&self.pid_file) {
            if proc_state(pid).is_some() {
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            }
        }
    }
}

fn write_executable_script(path: &Path, body: &str) {
    fs::write(path, body).expect("write stub script");
    let mut perms = fs::metadata(path).expect("stat stub script").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).expect("chmod +x stub script");
}

fn read_pid(pid_file: &Path) -> Option<u32> {
    fs::read_to_string(pid_file)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
}

fn wait_for_pid(pid_file: &Path, timeout: Duration) -> u32 {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(pid) = read_pid(pid_file) {
            return pid;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for stub to write pid to {}", pid_file.display());
}

/// Returns the Linux `/proc/<pid>/stat` state character (e.g. 'R', 'S', 'Z'),
/// or `None` when the process has exited and been reaped.
fn proc_state(pid: u32) -> Option<char> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_comm = stat.rsplit_once(") ")?.1;
    after_comm.chars().next()
}

fn assert_process_reaped(pid: u32, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        match proc_state(pid) {
            None => return,
            Some('Z') => {
                if Instant::now() >= deadline {
                    panic!("child process {pid} is still a zombie after {timeout:?}");
                }
            }
            Some(state) => {
                if Instant::now() >= deadline {
                    panic!("child process {pid} is still alive (state={state}) after {timeout:?}");
                }
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn redact_preserves_benign_log_line() {
    let line = "opening audio device alsa/CARD=HDMI,DEV=0 at 48000Hz";
    assert_eq!(redact_mpv_log_line(line), line);
}

#[test]
fn redact_strips_url_query_strings_and_keeps_base_url() {
    let line = "Opening https://cdn.example.com/live/stream.m3u8?token=abc&sig=xyz";
    let redacted = redact_mpv_log_line(line);

    assert!(
        redacted.contains("Opening "),
        "expected benign prefix to remain, got: {redacted}"
    );
    assert!(
        redacted.contains("https://cdn.example.com/live/stream.m3u8"),
        "expected URL path to remain, got: {redacted}"
    );
    for secret in ["?token=", "token=abc", "sig=xyz", "abc", "xyz"] {
        assert!(
            !redacted.contains(secret),
            "expected secret '{secret}' to be stripped, got: {redacted}"
        );
    }
}

#[test]
fn redact_strips_query_strings_across_multiple_urls() {
    let line = "fallback \"https://a.example/v.mp4?token=one&key=two\" then http://b.example/x.mp4?sig=three";
    let redacted = redact_mpv_log_line(line);

    assert!(
        redacted.contains("https://a.example/v.mp4"),
        "expected first URL base to remain, got: {redacted}"
    );
    assert!(
        redacted.contains("http://b.example/x.mp4"),
        "expected second URL base to remain, got: {redacted}"
    );
    for secret in ["one", "two", "three"] {
        assert!(
            !redacted.contains(secret),
            "expected secret '{secret}' to be stripped, got: {redacted}"
        );
    }
}

#[test]
fn redact_masks_key_value_secret_parameters() {
    let line = "debug: token=secret123 sig=deadbeef key=k999 auth=bearer_xyz ok=1";
    let redacted = redact_mpv_log_line(line);

    assert!(
        redacted.contains("debug:") && redacted.contains("ok=1"),
        "expected benign fields to remain, got: {redacted}"
    );
    for secret in ["secret123", "deadbeef", "k999", "bearer_xyz"] {
        assert!(
            !redacted.contains(secret),
            "expected secret '{secret}' to be redacted, got: {redacted}"
        );
    }
}

#[test]
fn redact_masks_authorization_and_cookie_headers() {
    let auth_line = "header Authorization: Bearer eyJhbGciOi.secret.token";
    let auth_redacted = redact_mpv_log_line(auth_line);
    assert!(
        auth_redacted.contains("header"),
        "expected benign prefix to remain, got: {auth_redacted}"
    );
    assert!(
        !auth_redacted.contains("eyJhbGciOi.secret.token"),
        "expected Authorization value to be redacted, got: {auth_redacted}"
    );

    let cookie_line = "header Cookie: session=abc123; csrf=xyz789";
    let cookie_redacted = redact_mpv_log_line(cookie_line);
    assert!(
        cookie_redacted.contains("header"),
        "expected benign prefix to remain, got: {cookie_redacted}"
    );
    for secret in ["abc123", "xyz789"] {
        assert!(
            !cookie_redacted.contains(secret),
            "expected Cookie secret '{secret}' to be redacted, got: {cookie_redacted}"
        );
    }
}

#[test]
fn spawn_passes_expected_flags_exchanges_command_and_terminates_on_drop() {
    let dir = TempDir::new("spawn");
    let sock_path = dir.path("mpv.sock");
    let args_file = dir.path("args.txt");
    let pid_file = dir.path("pid.txt");
    let cmds_file = dir.path("cmds.txt");
    let stub = dir.path("fake_mpv.py");

    let script = format!(
        r#"#!/usr/bin/env python3
import os, socket, sys, time

with open({pid_file:?}, "w", encoding="utf-8") as f:
    f.write(str(os.getpid()))

args = sys.argv[1:]
with open({args_file:?}, "w", encoding="utf-8") as f:
    for a in args:
        f.write(a + "\n")

sock_path = None
for a in args:
    if a.startswith("--input-ipc-server="):
        sock_path = a.split("=", 1)[1]

if not sock_path:
    sys.exit(2)

if os.path.exists(sock_path):
    os.unlink(sock_path)

srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
srv.bind(sock_path)
srv.listen(1)
conn, _ = srv.accept()
buf = b""
while True:
    chunk = conn.recv(4096)
    if not chunk:
        break
    buf += chunk
    while b"\n" in buf:
        line, buf = buf.split(b"\n", 1)
        with open({cmds_file:?}, "a", encoding="utf-8") as f:
            f.write(line.decode("utf-8", errors="replace") + "\n")
        conn.sendall(b'{{"error":"success"}}\n')

time.sleep(30)
"#,
        pid_file = pid_file.to_string_lossy(),
        args_file = args_file.to_string_lossy(),
        cmds_file = cmds_file.to_string_lossy(),
    );
    write_executable_script(&stub, &script);
    let _guard = PidCleanupGuard {
        pid_file: pid_file.clone(),
    };

    let audio_device = "CARD=HDMI,DEV=0";
    let mut driver = LinuxMpvDriver::spawn(
        &stub,
        &sock_path,
        audio_device,
        Duration::from_secs(2),
    )
    .expect("spawn fake mpv and connect IPC");

    let pid = wait_for_pid(&pid_file, Duration::from_secs(1));

    driver
        .set_paused(true)
        .expect("exchange set_paused command over spawned IPC socket");

    let args_raw = fs::read_to_string(&args_file).expect("read recorded argv");
    let args: Vec<&str> = args_raw.lines().collect();
    let expected_ipc = format!("--input-ipc-server={}", sock_path.display());
    let expected_ao_dev = format!("--audio-device=alsa/{audio_device}");

    for required in [
        "--idle",
        "--no-terminal",
        expected_ipc.as_str(),
        "--ao=alsa",
        expected_ao_dev.as_str(),
    ] {
        assert!(
            args.contains(&required),
            "expected flag '{required}' in spawned argv: {args:?}"
        );
    }

    let cmds = fs::read_to_string(&cmds_file).expect("read recorded IPC commands");
    assert!(
        cmds.contains("\"set_property\"") && cmds.contains("\"pause\"") && cmds.contains("true"),
        "expected pause IPC command to reach stub, got: {cmds}"
    );

    drop(driver);
    assert_process_reaped(pid, Duration::from_secs(1));
}

#[test]
fn spawn_missing_binary_returns_driver_error() {
    let dir = TempDir::new("missing");
    let missing_bin = dir.path("does-not-exist-mpv");
    let sock_path = dir.path("mpv.sock");

    let err = LinuxMpvDriver::spawn(
        &missing_bin,
        &sock_path,
        "CARD=HDMI,DEV=0",
        Duration::from_millis(250),
    )
    .expect_err("missing binary must fail");

    assert!(
        matches!(err, MpvError::Driver(_)),
        "expected MpvError::Driver for missing binary, got: {err:?}"
    );
}

#[test]
fn spawn_timeout_returns_driver_error_and_reaps_child() {
    let dir = TempDir::new("timeout");
    let sock_path = dir.path("never-created.sock");
    let pid_file = dir.path("pid.txt");
    let stub = dir.path("hang_mpv.py");

    let script = format!(
        r#"#!/usr/bin/env python3
import os, time

with open({pid_file:?}, "w", encoding="utf-8") as f:
    f.write(str(os.getpid()))

time.sleep(30)
"#,
        pid_file = pid_file.to_string_lossy(),
    );
    write_executable_script(&stub, &script);
    let _guard = PidCleanupGuard {
        pid_file: pid_file.clone(),
    };

    let err = LinuxMpvDriver::spawn(
        &stub,
        &sock_path,
        "CARD=HDMI,DEV=0",
        Duration::from_millis(400),
    )
    .expect_err("spawn must time out when IPC socket never appears");

    assert!(
        matches!(err, MpvError::Driver(_)),
        "expected MpvError::Driver on startup timeout, got: {err:?}"
    );

    let pid = wait_for_pid(&pid_file, Duration::from_secs(1));
    assert_process_reaped(pid, Duration::from_secs(1));
}

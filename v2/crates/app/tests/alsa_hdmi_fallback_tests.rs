//! Offline `[test-writer]` tests for `audio-hdmi` ALSA device fallback.
//!
//! Uses a temporary stub `aplay` script prepended to `PATH` (guarded by a
//! process-wide `Mutex` so parallel tests never race on `PATH`). Deterministic
//! and offline, with zero `#[ignore]` markers.

use app::{run_audio_smoke_candidates, AppError, SmokeTarget, ALSA_HDMI_CANDIDATES};

#[cfg(target_os = "linux")]
use std::ffi::OsString;
#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(target_os = "linux")]
use std::sync::{Mutex, MutexGuard};
#[cfg(target_os = "linux")]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "linux")]
static PATH_LOCK: Mutex<()> = Mutex::new(());
#[cfg(target_os = "linux")]
static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(target_os = "linux")]
struct StubAplayEnv {
    _lock: MutexGuard<'static, ()>,
    prev_path: Option<OsString>,
    dir: PathBuf,
    log_path: PathBuf,
}

#[cfg(target_os = "linux")]
impl StubAplayEnv {
    fn install(accepted_devices: &[&str]) -> Self {
        let lock = PATH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock must be after UNIX epoch")
            .as_nanos();
        let seq = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "zephyr-alsa-hdmi-stub-{}-{stamp}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create stub temp dir");

        let log_path = dir.join("aplay-calls.log");
        let stub_path = dir.join("aplay");

        let mut cases = String::new();
        for dev in accepted_devices {
            cases.push_str(&format!(
                "  \"{dev}\")\n    cat >/dev/null\n    exit 0\n    ;;\n"
            ));
        }

        let script = format!(
            "#!/bin/sh\n\
dev=\"\"\n\
while [ $# -gt 0 ]; do\n\
  case \"$1\" in\n\
    -D)\n\
      dev=\"$2\"\n\
      shift 2\n\
      ;;\n\
    *)\n\
      shift\n\
      ;;\n\
  esac\n\
done\n\
printf '%s\\n' \"$dev\" >> \"{}\"\n\
case \"$dev\" in\n\
{cases}\
  *)\n\
    cat >/dev/null\n\
    printf 'stub aplay rejected device: %s\\n' \"$dev\" >&2\n\
    exit 1\n\
    ;;\n\
esac\n",
            log_path.display()
        );

        fs::write(&stub_path, script).expect("write stub aplay script");
        let mut perms = fs::metadata(&stub_path)
            .expect("read stub metadata")
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&stub_path, perms).expect("chmod stub aplay executable");

        let prev_path = std::env::var_os("PATH");
        let mut new_path = dir.as_os_str().to_owned();
        if let Some(ref existing) = prev_path {
            new_path.push(":");
            new_path.push(existing);
        }
        std::env::set_var("PATH", new_path);

        Self {
            _lock: lock,
            prev_path,
            dir,
            log_path,
        }
    }

    fn invoked_devices(&self) -> Vec<String> {
        read_invoked_devices(&self.log_path)
    }
}

#[cfg(target_os = "linux")]
impl Drop for StubAplayEnv {
    fn drop(&mut self) {
        if let Some(prev) = self.prev_path.take() {
            std::env::set_var("PATH", prev);
        } else {
            std::env::remove_var("PATH");
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[cfg(target_os = "linux")]
fn read_invoked_devices(log_path: &Path) -> Vec<String> {
    if !log_path.exists() {
        return Vec::new();
    }
    fs::read_to_string(log_path)
        .expect("read stub aplay call log")
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn alsa_hdmi_candidates_matches_pi3_then_pi4_order() {
    assert_eq!(ALSA_HDMI_CANDIDATES, &["plughw:vc4hdmi", "plughw:vc4hdmi0"]);
}

#[test]
fn run_audio_smoke_candidates_returns_backend_error_on_empty_slice() {
    let err = run_audio_smoke_candidates(SmokeTarget::AudioHdmi, &[])
        .expect_err("empty candidate list must return AppError::Backend");
    match err {
        AppError::Backend { target, reason } => {
            assert_eq!(target, SmokeTarget::AudioHdmi.as_str());
            assert!(
                !reason.trim().is_empty(),
                "backend error reason must not be empty"
            );
        }
        other => panic!("expected AppError::Backend, got {other:?}"),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn run_audio_smoke_candidates_succeeds_on_first_without_invoking_second() {
    let env = StubAplayEnv::install(&["plughw:vc4hdmi", "plughw:vc4hdmi0"]);
    let report = run_audio_smoke_candidates(
        SmokeTarget::AudioHdmi,
        &["plughw:vc4hdmi", "plughw:vc4hdmi0"],
    )
    .expect("first candidate should succeed");

    assert_eq!(report.target, SmokeTarget::AudioHdmi);
    assert!(
        report.detail.contains("plughw:vc4hdmi"),
        "report detail should mention winning device plughw:vc4hdmi, got: {}",
        report.detail
    );
    assert!(
        !report.detail.contains("plughw:vc4hdmi0"),
        "report detail should not mention skipped device plughw:vc4hdmi0, got: {}",
        report.detail
    );
    assert_eq!(
        env.invoked_devices(),
        vec!["plughw:vc4hdmi"],
        "must stop after first working candidate and not invoke second"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn run_audio_smoke_candidates_falls_back_to_second_when_first_fails() {
    let env = StubAplayEnv::install(&["plughw:vc4hdmi0"]);
    let report = run_audio_smoke_candidates(
        SmokeTarget::AudioHdmi,
        &["plughw:vc4hdmi", "plughw:vc4hdmi0"],
    )
    .expect("should fall back to second candidate when first fails");

    assert_eq!(report.target, SmokeTarget::AudioHdmi);
    assert!(
        report.detail.contains("plughw:vc4hdmi0"),
        "report detail should mention winning fallback device plughw:vc4hdmi0, got: {}",
        report.detail
    );
    assert_eq!(
        env.invoked_devices(),
        vec!["plughw:vc4hdmi", "plughw:vc4hdmi0"],
        "must try first candidate, then fall back to second"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn run_audio_smoke_candidates_returns_backend_error_when_all_candidates_fail() {
    let env = StubAplayEnv::install(&[]);
    let err = run_audio_smoke_candidates(
        SmokeTarget::AudioHdmi,
        &["plughw:vc4hdmi", "plughw:vc4hdmi0"],
    )
    .expect_err("all failing candidates must return AppError::Backend");

    match err {
        AppError::Backend { target, reason } => {
            assert_eq!(target, SmokeTarget::AudioHdmi.as_str());
            assert!(
                !reason.trim().is_empty(),
                "backend error reason must not be empty"
            );
        }
        other => panic!("expected AppError::Backend, got {other:?}"),
    }
    assert_eq!(
        env.invoked_devices(),
        vec!["plughw:vc4hdmi", "plughw:vc4hdmi0"],
        "must attempt every candidate before returning error"
    );
}

//! Offline tests for `audio-hdmi` ALSA device fallback using `hal-alsa`'s
//! injectable [`AlsaPcmSink`] API instead of spawning an external `aplay` stub.

use std::sync::{Arc, Mutex};

use app::{run_audio_smoke_candidates_with, AppError, SmokeTarget, ALSA_HDMI_CANDIDATES};
use contracts::os::AudioError;
use hal_alsa::{AlsaPcmSink, LinuxAlsaBackend};

struct StubAlsaEnv {
    accepted: Vec<&'static str>,
    invoked: Mutex<Vec<String>>,
}

impl StubAlsaEnv {
    fn new(accepted: &[&'static str]) -> Arc<Self> {
        Arc::new(Self {
            accepted: accepted.to_vec(),
            invoked: Mutex::new(Vec::new()),
        })
    }

    fn invoked_devices(&self) -> Vec<String> {
        self.invoked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl AlsaPcmSink for StubAlsaEnv {
    fn open(&self, device_name: &str, _sample_rate_hz: u32, _channels: u16) -> Result<(), AudioError> {
        self.invoked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(device_name.to_owned());
        if self.accepted.contains(&device_name) {
            Ok(())
        } else {
            Err(AudioError::DeviceUnavailable {
                device_id: contracts::common::DeviceId(device_name.to_owned()),
                reason: format!("stub rejected device: {device_name}"),
            })
        }
    }

    fn write_frames(&self, _device_name: &str, frames: &[i16]) -> Result<usize, AudioError> {
        Ok(frames.len())
    }

    fn drain(&self, _device_name: &str) -> Result<(), AudioError> {
        Ok(())
    }

    fn close(&self, _device_name: &str) -> Result<(), AudioError> {
        Ok(())
    }
}

#[test]
fn alsa_hdmi_candidates_matches_pi3_then_pi4_order() {
    assert_eq!(ALSA_HDMI_CANDIDATES, &["plughw:vc4hdmi", "plughw:vc4hdmi0"]);
}

#[test]
fn run_audio_smoke_candidates_returns_backend_error_on_empty_slice() {
    let env = StubAlsaEnv::new(&[]);
    let err = run_audio_smoke_candidates_with(SmokeTarget::AudioHdmi, &[], |dev| {
        LinuxAlsaBackend::with_sink(dev, Arc::clone(&env))
    })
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
    let env = StubAlsaEnv::new(&["plughw:vc4hdmi", "plughw:vc4hdmi0"]);
    let report = run_audio_smoke_candidates_with(
        SmokeTarget::AudioHdmi,
        &["plughw:vc4hdmi", "plughw:vc4hdmi0"],
        |dev| LinuxAlsaBackend::with_sink(dev, Arc::clone(&env)),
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
    let env = StubAlsaEnv::new(&["plughw:vc4hdmi0"]);
    let report = run_audio_smoke_candidates_with(
        SmokeTarget::AudioHdmi,
        &["plughw:vc4hdmi", "plughw:vc4hdmi0"],
        |dev| LinuxAlsaBackend::with_sink(dev, Arc::clone(&env)),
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
    let env = StubAlsaEnv::new(&[]);
    let err = run_audio_smoke_candidates_with(
        SmokeTarget::AudioHdmi,
        &["plughw:vc4hdmi", "plughw:vc4hdmi0"],
        |dev| LinuxAlsaBackend::with_sink(dev, Arc::clone(&env)),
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

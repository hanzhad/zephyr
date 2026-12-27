//! Deterministic regression tests for PR #159 (`KA-6`) auto-review findings.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use app::{
    run_audio_smoke_candidates_with, run_smoke, run_smoke_with_probes, AppError, RealSmokeProbes,
    SmokeProbes, SmokeTarget,
};
use contracts::common::DeviceId;
use contracts::os::AudioError;
use hal_alsa::AlsaPcmPort;
use hal_wifi::{LinuxWifiStatus, WifiStatusPort};

const ALL_TARGETS: [SmokeTarget; 7] = [
    SmokeTarget::Compositor,
    SmokeTarget::DisplayHdmi,
    SmokeTarget::AudioHdmi,
    SmokeTarget::AudioJack,
    SmokeTarget::HalCec,
    SmokeTarget::HalInput,
    SmokeTarget::HalWifi,
];

struct AvailableButOpenFailsPort {
    open_calls: Arc<AtomicUsize>,
}

impl AlsaPcmPort for AvailableButOpenFailsPort {
    fn open(
        &self,
        device_id: &DeviceId,
        _sample_rate_hz: u32,
        _channels: u16,
    ) -> Result<(), AudioError> {
        self.open_calls.fetch_add(1, Ordering::SeqCst);
        Err(AudioError::DeviceUnavailable {
            device_id: device_id.clone(),
            reason: "stub open failure".to_owned(),
        })
    }

    fn write_frames(&self, _device_id: &DeviceId, _frames: &[i16]) -> Result<usize, AudioError> {
        panic!("write_frames must not be called when open fails");
    }

    fn close(&self, _device_id: &DeviceId) -> Result<(), AudioError> {
        Ok(())
    }

    fn is_available(&self, _device_id: &DeviceId) -> bool {
        true
    }
}

#[test]
fn real_smoke_probes_match_live_run_smoke_across_all_targets() {
    for target in ALL_TARGETS {
        let expected = run_smoke(target)
            .map(|report| report.detail)
            .map_err(|err| err.to_string());
        let summary = run_smoke_with_probes(target, &RealSmokeProbes);
        assert_eq!(summary.outcomes.len(), 1);
        assert_eq!(summary.outcomes[0].target, target);
        assert_eq!(
            summary.outcomes[0].result, expected,
            "RealSmokeProbes must delegate directly to live::run_smoke for {target:?}"
        );
    }
}

#[test]
fn run_audio_smoke_candidates_fails_when_open_fails_even_if_available() {
    let open_calls = Arc::new(AtomicUsize::new(0));
    let err = run_audio_smoke_candidates_with(
        SmokeTarget::AudioHdmi,
        &["plughw:stub0", "plughw:stub1"],
        |_| AvailableButOpenFailsPort {
            open_calls: Arc::clone(&open_calls),
        },
    )
    .expect_err("open() failure must fail audio smoke even when is_available() is true");

    assert_eq!(
        open_calls.load(Ordering::SeqCst),
        2,
        "must actually call open() for every candidate instead of stopping at is_available()"
    );
    match err {
        AppError::Backend { target, reason } => {
            assert_eq!(target, SmokeTarget::AudioHdmi.as_str());
            assert!(
                reason.contains("stub open failure"),
                "expected error reason to preserve open failure, got: {reason}"
            );
        }
        other => panic!("expected AppError::Backend, got {other:?}"),
    }
}

#[test]
fn hal_wifi_probe_follows_wifi_status_port_without_proc_net_wireless_error() {
    let expected_status = format!("{:?}", LinuxWifiStatus::default_linux().status());
    let probe_result = RealSmokeProbes.hal_wifi();
    let probe_detail = probe_result.expect(
        "hal_wifi must delegate to WifiStatusPort::status() and not fail on /proc/net/wireless",
    );
    assert_eq!(probe_detail, expected_status);
    assert!(
        !probe_detail.contains("/proc/net/wireless"),
        "hal_wifi output must not depend on /proc/net/wireless line count: {probe_detail}"
    );
}
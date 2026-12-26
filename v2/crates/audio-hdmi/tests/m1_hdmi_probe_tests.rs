//! M1 acceptance tests for real `HdmiAudioOutput::is_available()` probing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use audio::AudioOutput;
use audio_hdmi::HdmiAudioOutput;
use contracts::common::DeviceId;
use contracts::os::AudioError;
use hal_alsa::{AlsaPcmPort, FakeAlsaBackend};

struct ProbeablePcmPort {
    available: AtomicBool,
}

impl AlsaPcmPort for ProbeablePcmPort {
    fn open(
        &self,
        _device_id: &DeviceId,
        _sample_rate_hz: u32,
        _channels: u16,
    ) -> Result<(), AudioError> {
        Ok(())
    }

    fn write_frames(&self, _device_id: &DeviceId, frames: &[i16]) -> Result<usize, AudioError> {
        Ok(frames.len())
    }

    fn close(&self, _device_id: &DeviceId) -> Result<(), AudioError> {
        Ok(())
    }

    fn is_available(&self, _device_id: &DeviceId) -> bool {
        self.available.load(Ordering::SeqCst)
    }
}

#[test]
fn hdmi_is_available_reflects_fake_backend_device_state() {
    let dev_id = DeviceId("plughw:vc4hdmi".to_owned());

    let missing = Arc::new(FakeAlsaBackend::new());
    let out_missing = HdmiAudioOutput::new(dev_id.clone(), missing, 48_000, 2);
    assert!(
        !out_missing.is_available(),
        "unregistered HDMI device must not report available"
    );

    let unplugged = Arc::new(
        FakeAlsaBackend::new().with_unavailable_device(dev_id.clone(), "no EDID"),
    );
    let out_unplugged = HdmiAudioOutput::new(dev_id.clone(), unplugged, 48_000, 2);
    assert!(
        !out_unplugged.is_available(),
        "unavailable HDMI device must not report available"
    );

    let present = Arc::new(FakeAlsaBackend::new().with_mixerless_device(dev_id.clone()));
    let out_present = HdmiAudioOutput::new(dev_id, present, 48_000, 2);
    assert!(
        out_present.is_available(),
        "registered HDMI device must report available"
    );
}

#[test]
fn hdmi_is_available_delegates_to_pcm_port_probe() {
    let port = Arc::new(ProbeablePcmPort {
        available: AtomicBool::new(false),
    });
    let output = HdmiAudioOutput::new(
        DeviceId("plughw:vc4hdmi0".to_owned()),
        Arc::clone(&port),
        48_000,
        2,
    );

    assert!(!output.is_available());
    port.available.store(true, Ordering::SeqCst);
    assert!(output.is_available());
}

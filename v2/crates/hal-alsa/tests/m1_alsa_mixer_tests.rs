//! M1 acceptance tests for `LinuxAlsaBackend` mixer port, device constants,
//! and runtime `dlopen("libasound.so.2")` fallback behavior.

use std::sync::{Arc, Mutex};

use contracts::common::DeviceId;
use contracts::os::AudioError;
use hal_alsa::{
    AlsaMixerPort, AlsaMixerSink, AlsaPcmSink, LibAsoundShim, LinuxAlsaBackend,
    ALSA_HDMI_CANDIDATES, ALSA_JACK_DEVICE,
};

fn dev(id: &str) -> DeviceId {
    DeviceId(id.to_owned())
}

fn assert_mixer_port<T: AlsaMixerPort + Send + Sync>() {}

#[derive(Default)]
struct NoopPcmSink;

impl AlsaPcmSink for NoopPcmSink {
    fn open(
        &self,
        _device_name: &str,
        _sample_rate_hz: u32,
        _channels: u16,
    ) -> Result<(), AudioError> {
        Ok(())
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

struct FakeMixerState {
    volume: u8,
    muted: bool,
    calls: Vec<String>,
}

struct FakeMixerSink {
    state: Mutex<FakeMixerState>,
}

impl FakeMixerSink {
    fn new(initial_volume: u8) -> Self {
        Self {
            state: Mutex::new(FakeMixerState {
                volume: initial_volume.min(100),
                muted: false,
                calls: Vec::new(),
            }),
        }
    }

    fn is_muted(&self) -> bool {
        self.state.lock().unwrap().muted
    }

    fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }
}

impl AlsaMixerSink for FakeMixerSink {
    fn get_volume(&self, device_name: &str) -> Result<u8, AudioError> {
        let mut s = self.state.lock().unwrap();
        s.calls.push(format!("get_volume:{device_name}"));
        Ok(s.volume)
    }

    fn set_volume(&self, device_name: &str, volume: u8) -> Result<(), AudioError> {
        let mut s = self.state.lock().unwrap();
        s.calls.push(format!("set_volume:{device_name}:{volume}"));
        s.volume = volume;
        Ok(())
    }

    fn set_mute(&self, device_name: &str, muted: bool) -> Result<(), AudioError> {
        let mut s = self.state.lock().unwrap();
        s.calls.push(format!("set_mute:{device_name}:{muted}"));
        s.muted = muted;
        Ok(())
    }
}

#[test]
fn linux_alsa_backend_implements_mixer_port_with_volume_and_mute() {
    assert_mixer_port::<LinuxAlsaBackend>();

    let mixer = Arc::new(FakeMixerSink::new(40));
    let backend = LinuxAlsaBackend::with_sinks(
        ALSA_JACK_DEVICE,
        Arc::new(NoopPcmSink),
        Arc::clone(&mixer),
    );
    let port: &dyn AlsaMixerPort = &backend;
    let id = dev(ALSA_JACK_DEVICE);

    assert_eq!(port.get_volume(&id), Ok(40));

    port.set_volume(&id, 0).expect("set_volume(0) should succeed");
    assert_eq!(port.get_volume(&id), Ok(0));

    port.set_volume(&id, 75)
        .expect("set_volume(75) should succeed");
    assert_eq!(port.get_volume(&id), Ok(75));

    port.set_volume(&id, 100)
        .expect("set_volume(100) should succeed");
    assert_eq!(port.get_volume(&id), Ok(100));

    port.set_volume(&id, 150)
        .expect("set_volume(150) should clamp to 100");
    assert_eq!(port.get_volume(&id), Ok(100));

    port.set_mute(&id, true)
        .expect("set_mute(true) should succeed");
    assert!(mixer.is_muted());

    port.set_mute(&id, false)
        .expect("set_mute(false) should succeed");
    assert!(!mixer.is_muted());

    assert!(mixer
        .calls()
        .iter()
        .any(|c| c == "set_volume:hw:Headphones:100"));
    assert!(mixer
        .calls()
        .iter()
        .any(|c| c == "set_mute:hw:Headphones:true"));
    assert!(mixer
        .calls()
        .iter()
        .any(|c| c == "set_mute:hw:Headphones:false"));
}

#[test]
fn alsa_device_candidates_preserve_pi_hdmi_and_jack_names() {
    assert_eq!(ALSA_HDMI_CANDIDATES, &["plughw:vc4hdmi", "plughw:vc4hdmi0"]);
    assert_eq!(ALSA_JACK_DEVICE, "hw:Headphones");
}

#[test]
fn libasound_shim_returns_device_unavailable_when_library_missing() {
    let err = LibAsoundShim::load_named("libasound-nonexistent-m1-test.so.99")
        .expect_err("missing shared library must return DeviceUnavailable instead of panicking");
    assert!(
        matches!(err, AudioError::DeviceUnavailable { ref reason, .. } if reason.contains("libasound")),
        "expected DeviceUnavailable mentioning libasound, got {err:?}"
    );
}

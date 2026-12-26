//! M1 acceptance tests verifying `JackAudioOutput<LinuxAlsaBackend>` compilation
//! and runtime delegation.

use std::sync::{Arc, Mutex};

use audio::AudioOutput;
use audio_jack::JackAudioOutput;
use contracts::common::DeviceId;
use contracts::os::{AudioError, AudioOutputKind};
use hal_alsa::{AlsaMixerSink, AlsaPcmSink, LinuxAlsaBackend, ALSA_JACK_DEVICE};

#[derive(Default)]
struct State {
    open: bool,
    volume: u8,
    muted: bool,
    written: usize,
    available: bool,
}

#[derive(Clone)]
struct FakeLinuxSink(Arc<Mutex<State>>);

impl FakeLinuxSink {
    fn new(available: bool, initial_volume: u8) -> Self {
        Self(Arc::new(Mutex::new(State {
            open: false,
            volume: initial_volume,
            muted: false,
            written: 0,
            available,
        })))
    }
}

impl AlsaPcmSink for FakeLinuxSink {
    fn open(
        &self,
        _device_name: &str,
        _sample_rate_hz: u32,
        _channels: u16,
    ) -> Result<(), AudioError> {
        self.0.lock().unwrap().open = true;
        Ok(())
    }

    fn write_frames(&self, _device_name: &str, frames: &[i16]) -> Result<usize, AudioError> {
        self.0.lock().unwrap().written += frames.len();
        Ok(frames.len())
    }

    fn drain(&self, _device_name: &str) -> Result<(), AudioError> {
        Ok(())
    }

    fn close(&self, _device_name: &str) -> Result<(), AudioError> {
        self.0.lock().unwrap().open = false;
        Ok(())
    }

    fn is_available(&self, _device_name: &str) -> bool {
        self.0.lock().unwrap().available
    }
}

impl AlsaMixerSink for FakeLinuxSink {
    fn get_volume(&self, _device_name: &str) -> Result<u8, AudioError> {
        Ok(self.0.lock().unwrap().volume)
    }

    fn set_volume(&self, _device_name: &str, volume: u8) -> Result<(), AudioError> {
        self.0.lock().unwrap().volume = volume;
        Ok(())
    }

    fn set_mute(&self, _device_name: &str, muted: bool) -> Result<(), AudioError> {
        self.0.lock().unwrap().muted = muted;
        Ok(())
    }
}

#[test]
fn jack_audio_output_compiles_and_operates_with_linux_alsa_backend() {
    let sink = Arc::new(FakeLinuxSink::new(true, 30));
    let backend = Arc::new(LinuxAlsaBackend::with_sinks(
        ALSA_JACK_DEVICE,
        Arc::clone(&sink),
        Arc::clone(&sink),
    ));
    let mut output: JackAudioOutput<LinuxAlsaBackend> =
        JackAudioOutput::new(backend, DeviceId(ALSA_JACK_DEVICE.to_owned()));

    assert_eq!(output.route().kind, AudioOutputKind::Jack);
    assert!(output.is_available());

    output.open().expect("open should succeed");
    assert_eq!(output.write_frames(&[100, -100, 200, -200]), Ok(4));
    output.set_volume(80).expect("set_volume should succeed");
    output.set_muted(true).expect("set_muted should succeed");
    output.drain().expect("drain should succeed");

    let s = sink.0.lock().unwrap();
    assert!(!s.open);
    assert_eq!(s.written, 4);
    assert_eq!(s.volume, 80);
    assert!(s.muted);
}

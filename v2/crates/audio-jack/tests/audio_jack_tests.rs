//! Acceptance tests for `audio_jack` (`JackAudioOutput` over `hal_alsa`).
//!
//! Required dependencies in `v2/crates/audio-jack/Cargo.toml` (no direct `alsa` dep; Law 3):
//! ```toml
//! [dependencies]
//! audio = { path = "../audio" }
//! contracts = { path = "../contracts" }
//! hal-alsa = { path = "../hal-alsa" }
//! ```
//!
//! Expected public API exported from `audio_jack`:
//! ```ignore
//! use std::sync::Arc;
//! use audio::AudioOutput;
//! use contracts::common::DeviceId;
//! use contracts::os::AudioError;
//! use hal_alsa::{AlsaMixerPort, AlsaPcmPort};
//!
//! pub struct JackAudioOutput<B> { /* ... */ }
//!
//! impl<B: AlsaMixerPort + AlsaPcmPort + Send + Sync> JackAudioOutput<B> {
//!     pub fn new(backend: Arc<B>, device_id: DeviceId) -> Self;
//!     pub fn write_frames(&mut self, frames: &[i16]) -> Result<usize, AudioError>;
//!     pub fn drain(&mut self) -> Result<(), AudioError>;
//! }
//!
//! impl<B: AlsaMixerPort + AlsaPcmPort + Send + Sync> AudioOutput for JackAudioOutput<B> {
//!     fn route(&self) -> AudioRoute;
//!     fn is_available(&self) -> bool;
//!     fn open(&mut self) -> Result<(), AudioError>;
//!     fn set_volume(&mut self, volume: u8) -> Result<(), AudioError>;
//!     fn set_muted(&mut self, muted: bool) -> Result<(), AudioError>;
//! }
//! ```

use std::sync::Arc;

use audio::{AudioOutput, AudioRouter};
use audio_jack::JackAudioOutput;
use contracts::common::DeviceId;
use contracts::os::{AudioError, AudioOutputKind, OsEvent};
use hal_alsa::{AlsaMixerPort, FakeAlsaBackend};

fn dev(id: &str) -> DeviceId {
    DeviceId(id.to_owned())
}

fn assert_audio_output<T: AudioOutput + Send + Sync>() {}

#[test]
fn jack_audio_output_implements_audio_output_trait() {
    assert_audio_output::<JackAudioOutput<FakeAlsaBackend>>();
}

#[test]
fn route_reports_jack_kind_and_configured_device_id() {
    let device_id = dev("plughw:Headphones");
    let backend = Arc::new(FakeAlsaBackend::new().with_device(device_id.clone(), 50));
    let output = JackAudioOutput::new(backend, device_id.clone());

    let route = output.route();
    assert_eq!(route.kind, AudioOutputKind::Jack);
    assert_eq!(route.device_id, device_id);
    assert!(!route.label.is_empty());
}

#[test]
fn availability_reflects_backend_device_state() {
    let jack_ok = dev("plughw:Headphones");
    let jack_missing = dev("plughw:Missing");
    let jack_down = dev("plughw:Unplugged");
    let jack_mixerless = dev("plughw:HeadphonesNoMixer");

    let backend = Arc::new(
        FakeAlsaBackend::new()
            .with_device(jack_ok.clone(), 60)
            .with_unavailable_device(jack_down.clone(), "unplugged")
            .with_mixerless_device(jack_mixerless.clone()),
    );

    assert!(JackAudioOutput::new(Arc::clone(&backend), jack_ok).is_available());
    assert!(!JackAudioOutput::new(Arc::clone(&backend), jack_missing).is_available());
    assert!(!JackAudioOutput::new(Arc::clone(&backend), jack_down).is_available());
    assert!(JackAudioOutput::new(Arc::clone(&backend), jack_mixerless).is_available());
}

#[test]
fn open_write_frames_and_drain_lifecycle() {
    let device_id = dev("plughw:Headphones");
    let backend = Arc::new(FakeAlsaBackend::new().with_device(device_id.clone(), 50));
    let mut output = JackAudioOutput::new(Arc::clone(&backend), device_id.clone());

    assert!(!backend.is_open(&device_id));
    assert_eq!(backend.written_frames(&device_id), 0);

    output
        .open()
        .expect("open should succeed on available jack device");
    assert!(backend.is_open(&device_id));

    let samples = [0_i16, 1024, -1024, 2048, -2048, 0];
    let written = output
        .write_frames(&samples)
        .expect("write_frames should succeed after open");
    assert_eq!(written, samples.len());
    assert_eq!(backend.written_frames(&device_id), samples.len());

    let more_samples = [512_i16, -512, 256, -256];
    let written_more = output
        .write_frames(&more_samples)
        .expect("second write_frames should succeed");
    assert_eq!(written_more, more_samples.len());
    assert_eq!(
        backend.written_frames(&device_id),
        samples.len() + more_samples.len()
    );

    output.drain().expect("drain should succeed on open stream");
    assert!(!backend.is_open(&device_id));
}

#[test]
fn volume_and_mute_forward_to_alsa_mixer() {
    let device_id = dev("plughw:Headphones");
    let backend = Arc::new(FakeAlsaBackend::new().with_device(device_id.clone(), 35));
    let mut output = JackAudioOutput::new(Arc::clone(&backend), device_id.clone());

    output.set_volume(72).expect("set_volume(72) should succeed");
    assert_eq!(backend.get_volume(&device_id), Ok(72));

    output.set_volume(0).expect("set_volume(0) should succeed");
    assert_eq!(backend.get_volume(&device_id), Ok(0));

    output
        .set_volume(100)
        .expect("set_volume(100) should succeed");
    assert_eq!(backend.get_volume(&device_id), Ok(100));

    output.set_muted(true).expect("set_muted(true) should succeed");
    assert_eq!(backend.is_muted(&device_id), Some(true));

    output
        .set_muted(false)
        .expect("set_muted(false) should succeed");
    assert_eq!(backend.is_muted(&device_id), Some(false));
}

#[test]
fn write_frames_before_open_propagates_stream_failed() {
    let device_id = dev("plughw:Headphones");
    let backend = Arc::new(FakeAlsaBackend::new().with_device(device_id.clone(), 50));
    let mut output = JackAudioOutput::new(backend, device_id);

    let err = output
        .write_frames(&[1_i16, 2, 3, 4])
        .expect_err("write_frames before open must fail");
    assert!(
        matches!(err, AudioError::StreamFailed { .. }),
        "expected StreamFailed, got {err:?}"
    );
}

#[test]
fn unavailable_device_propagates_device_unavailable_errors() {
    let device_id = dev("plughw:Unplugged");
    let backend = Arc::new(
        FakeAlsaBackend::new().with_unavailable_device(device_id.clone(), "jack unplugged"),
    );
    let mut output = JackAudioOutput::new(backend, device_id.clone());

    let expected = AudioError::DeviceUnavailable {
        device_id: device_id.clone(),
        reason: "jack unplugged".to_owned(),
    };

    assert_eq!(output.open(), Err(expected.clone()));
    assert_eq!(output.set_volume(40), Err(expected.clone()));
    assert_eq!(output.set_muted(true), Err(expected.clone()));
    assert_eq!(output.write_frames(&[0_i16, 0]), Err(expected.clone()));
    assert_eq!(output.drain(), Err(expected));
}

#[test]
fn mixerless_device_propagates_no_hardware_mixer() {
    let device_id = dev("plughw:HeadphonesNoMixer");
    let backend = Arc::new(FakeAlsaBackend::new().with_mixerless_device(device_id.clone()));
    let mut output = JackAudioOutput::new(Arc::clone(&backend), device_id.clone());

    assert_eq!(output.set_volume(50), Err(AudioError::NoHardwareMixer));
    assert_eq!(output.set_muted(true), Err(AudioError::NoHardwareMixer));

    output
        .open()
        .expect("open should still succeed on mixerless device");
    assert!(backend.is_open(&device_id));
}

#[test]
fn audio_router_selects_jack_output_and_forwards_mixer_state() {
    let device_id = dev("plughw:Headphones");
    let backend = Arc::new(FakeAlsaBackend::new().with_device(device_id.clone(), 20));
    let output = JackAudioOutput::new(Arc::clone(&backend), device_id.clone());

    let mut router = AudioRouter::new(vec![Box::new(output)]);
    router.set_volume(65).expect("router caches volume");
    router.set_muted(true).expect("router caches mute");

    let events = router
        .select_best()
        .expect("router should select available jack output");
    assert_eq!(events.len(), 1);
    assert!(matches!(
        &events[0],
        OsEvent::AudioRouteChanged { route, is_fallback: true }
            if route.kind == AudioOutputKind::Jack && route.device_id == device_id
    ));
    assert!(backend.is_open(&device_id));
    assert_eq!(backend.get_volume(&device_id), Ok(65));
    assert_eq!(backend.is_muted(&device_id), Some(true));
}

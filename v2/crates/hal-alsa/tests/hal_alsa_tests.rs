//! Acceptance tests for `hal_alsa` typed ALSA PCM/mixer ports and fake backend.
//!
//! Expected public API of `hal_alsa`:
//!
//! ```rust
//! use contracts::common::DeviceId;
//! use contracts::os::AudioError;
//!
//! pub trait AlsaMixerPort: Send + Sync {
//!     fn get_volume(&self, device_id: &DeviceId) -> Result<u8, AudioError>;
//!     fn set_volume(&self, device_id: &DeviceId, volume: u8) -> Result<(), AudioError>;
//!     fn set_mute(&self, device_id: &DeviceId, muted: bool) -> Result<(), AudioError>;
//! }
//!
//! pub trait AlsaPcmPort: Send + Sync {
//!     fn open(&self, device_id: &DeviceId, sample_rate_hz: u32, channels: u16) -> Result<(), AudioError>;
//!     fn write_frames(&self, device_id: &DeviceId, frames: &[i16]) -> Result<usize, AudioError>;
//!     fn close(&self, device_id: &DeviceId) -> Result<(), AudioError>;
//! }
//!
//! pub struct FakeAlsaBackend { /* ... */ }
//!
//! impl FakeAlsaBackend {
//!     pub fn new() -> Self;
//!     pub fn with_device(self, device_id: DeviceId, initial_volume: u8) -> Self;
//!     pub fn with_mixerless_device(self, device_id: DeviceId) -> Self;
//!     pub fn with_unavailable_device(self, device_id: DeviceId, reason: impl Into<String>) -> Self;
//!     pub fn is_muted(&self, device_id: &DeviceId) -> Option<bool>;
//!     pub fn is_open(&self, device_id: &DeviceId) -> bool;
//!     pub fn written_frames(&self, device_id: &DeviceId) -> usize;
//! }
//! ```

use contracts::common::DeviceId;
use contracts::os::AudioError;
use hal_alsa::{AlsaMixerPort, AlsaPcmPort, FakeAlsaBackend};

fn dev(id: &str) -> DeviceId {
    DeviceId(id.to_owned())
}

fn assert_alsa_ports<T: AlsaMixerPort + AlsaPcmPort + Send + Sync>() {}

#[test]
fn fake_alsa_backend_satisfies_mixer_and_pcm_ports() {
    assert_alsa_ports::<FakeAlsaBackend>();
}

#[test]
fn mixer_get_set_volume_and_mute_round_trip() {
    let jack = dev("plughw:Headphones");
    let backend = FakeAlsaBackend::new().with_device(jack.clone(), 40);

    assert_eq!(backend.get_volume(&jack), Ok(40));
    assert_eq!(backend.is_muted(&jack), Some(false));

    backend
        .set_volume(&jack, 75)
        .expect("set_volume should succeed on mixer-capable device");
    assert_eq!(backend.get_volume(&jack), Ok(75));

    backend
        .set_volume(&jack, 0)
        .expect("set_volume(0) should succeed");
    assert_eq!(backend.get_volume(&jack), Ok(0));

    backend
        .set_volume(&jack, 100)
        .expect("set_volume(100) should succeed");
    assert_eq!(backend.get_volume(&jack), Ok(100));

    backend
        .set_mute(&jack, true)
        .expect("set_mute(true) should succeed");
    assert_eq!(backend.is_muted(&jack), Some(true));

    backend
        .set_mute(&jack, false)
        .expect("set_mute(false) should succeed");
    assert_eq!(backend.is_muted(&jack), Some(false));
}

#[test]
fn mixerless_vc4hdmi_returns_no_hardware_mixer_but_allows_pcm() {
    let hdmi = dev("hw:vc4hdmi0");
    let backend = FakeAlsaBackend::new().with_mixerless_device(hdmi.clone());

    assert_eq!(backend.get_volume(&hdmi), Err(AudioError::NoHardwareMixer));
    assert_eq!(
        backend.set_volume(&hdmi, 60),
        Err(AudioError::NoHardwareMixer)
    );
    assert_eq!(
        backend.set_mute(&hdmi, true),
        Err(AudioError::NoHardwareMixer)
    );

    backend
        .open(&hdmi, 48_000, 2)
        .expect("mixerless vc4hdmi should still open PCM");
    assert!(backend.is_open(&hdmi));

    let samples = [0i16; 8];
    assert_eq!(backend.write_frames(&hdmi, &samples), Ok(samples.len()));
    assert_eq!(backend.written_frames(&hdmi), samples.len());

    backend
        .close(&hdmi)
        .expect("closing open vc4hdmi PCM stream should succeed");
    assert!(!backend.is_open(&hdmi));
}

#[test]
fn pcm_open_write_frames_and_close_round_trip() {
    let dev_id = dev("plughw:USB");
    let backend = FakeAlsaBackend::new().with_device(dev_id.clone(), 50);

    assert!(!backend.is_open(&dev_id));
    assert_eq!(backend.written_frames(&dev_id), 0);

    backend
        .open(&dev_id, 44_100, 2)
        .expect("open should succeed for available device");
    assert!(backend.is_open(&dev_id));

    let first = [1i16, -1, 2, -2];
    let second = [3i16, -3, 4, -4, 5, -5];
    assert_eq!(backend.write_frames(&dev_id, &first), Ok(first.len()));
    assert_eq!(backend.write_frames(&dev_id, &second), Ok(second.len()));
    assert_eq!(backend.written_frames(&dev_id), first.len() + second.len());

    backend.close(&dev_id).expect("close should succeed");
    assert!(!backend.is_open(&dev_id));

    let err = backend
        .write_frames(&dev_id, &first)
        .expect_err("writing to a closed PCM device must fail");
    assert!(
        matches!(err, AudioError::StreamFailed { .. }),
        "expected StreamFailed after close, got {err:?}"
    );
}

#[test]
fn unavailable_device_maps_to_device_unavailable_error() {
    let bt = dev("bluealsa:AA:BB:CC");
    let backend = FakeAlsaBackend::new().with_unavailable_device(bt.clone(), "unplugged");

    for res in [
        backend.get_volume(&bt).map(|_| ()),
        backend.set_volume(&bt, 50),
        backend.set_mute(&bt, true),
        backend.open(&bt, 48_000, 2),
        backend.write_frames(&bt, &[0i16; 4]).map(|_| ()),
        backend.close(&bt),
    ] {
        match res {
            Err(AudioError::DeviceUnavailable { device_id, reason }) => {
                assert_eq!(device_id, bt);
                assert!(
                    reason.contains("unplugged"),
                    "expected reason to contain 'unplugged', got {reason:?}"
                );
            }
            other => panic!("expected DeviceUnavailable for {bt:?}, got {other:?}"),
        }
    }
}

#[test]
fn unknown_device_maps_to_device_unavailable_error() {
    let missing = dev("hw:nonexistent");
    let backend = FakeAlsaBackend::new();

    for res in [
        backend.get_volume(&missing).map(|_| ()),
        backend.set_volume(&missing, 25),
        backend.set_mute(&missing, false),
        backend.open(&missing, 48_000, 2),
        backend.write_frames(&missing, &[0i16; 2]).map(|_| ()),
        backend.close(&missing),
    ] {
        match res {
            Err(AudioError::DeviceUnavailable { device_id, reason }) => {
                assert_eq!(device_id, missing);
                assert!(!reason.is_empty(), "reason must not be empty");
            }
            other => panic!("expected DeviceUnavailable for {missing:?}, got {other:?}"),
        }
    }
}
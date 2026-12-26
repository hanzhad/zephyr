//! Typed ALSA mixer and PCM ports with an in-memory fake backend for testing.

mod libasound;
mod linux;

pub use libasound::LibAsoundShim;
pub use linux::{
    generate_sine_440hz_pcm, AlsaMixerSink, AlsaPcmSink, LinuxAlsaBackend, ALSA_HDMI_CANDIDATES,
    ALSA_JACK_DEVICE,
};

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use contracts::common::DeviceId;
use contracts::os::AudioError;

/// Hardware mixer control port for an ALSA device.
pub trait AlsaMixerPort: Send + Sync {
    /// Returns the current device volume in the `0..=100` range.
    fn get_volume(&self, device_id: &DeviceId) -> Result<u8, AudioError>;

    /// Sets the device volume (clamped to `0..=100`).
    fn set_volume(&self, device_id: &DeviceId, volume: u8) -> Result<(), AudioError>;

    /// Sets the device mute state.
    fn set_mute(&self, device_id: &DeviceId, muted: bool) -> Result<(), AudioError>;
}

/// PCM stream lifecycle and frame output port for an ALSA device.
pub trait AlsaPcmPort: Send + Sync {
    /// Opens a PCM stream for `device_id`.
    fn open(
        &self,
        device_id: &DeviceId,
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), AudioError>;

    /// Writes interleaved PCM `i16` samples to an open stream.
    fn write_frames(&self, device_id: &DeviceId, frames: &[i16]) -> Result<usize, AudioError>;

    /// Drains buffered PCM frames for `device_id`.
    fn drain(&self, _device_id: &DeviceId) -> Result<(), AudioError> {
        Ok(())
    }

    /// Closes the PCM stream for `device_id`.
    fn close(&self, device_id: &DeviceId) -> Result<(), AudioError>;

    /// Reports whether `device_id` is currently available for playback.
    fn is_available(&self, _device_id: &DeviceId) -> bool {
        true
    }
}

#[derive(Clone, Debug)]
struct MixerState {
    volume: u8,
    muted: bool,
}

#[derive(Clone, Debug)]
struct AvailableDevice {
    mixer: Option<MixerState>,
    open: bool,
    written_frames: usize,
}

#[derive(Clone, Debug)]
enum FakeDeviceState {
    Available(AvailableDevice),
    Unavailable { reason: String },
}

/// Thread-safe in-memory fake ALSA backend implementing [`AlsaMixerPort`] and [`AlsaPcmPort`].
#[derive(Debug, Default)]
pub struct FakeAlsaBackend {
    devices: Mutex<HashMap<DeviceId, FakeDeviceState>>,
}

impl FakeAlsaBackend {
    /// Creates an empty fake ALSA backend with no registered devices.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an available device with hardware mixer controls.
    pub fn with_device(self, device_id: DeviceId, initial_volume: u8) -> Self {
        self.lock_devices().insert(
            device_id,
            FakeDeviceState::Available(AvailableDevice {
                mixer: Some(MixerState {
                    volume: initial_volume.min(100),
                    muted: false,
                }),
                open: false,
                written_frames: 0,
            }),
        );
        self
    }

    /// Registers an available device without a hardware mixer (e.g. `hw:vc4hdmi0`).
    pub fn with_mixerless_device(self, device_id: DeviceId) -> Self {
        self.lock_devices().insert(
            device_id,
            FakeDeviceState::Available(AvailableDevice {
                mixer: None,
                open: false,
                written_frames: 0,
            }),
        );
        self
    }

    /// Registers a device that is currently unavailable and reports `reason`.
    pub fn with_unavailable_device(self, device_id: DeviceId, reason: impl Into<String>) -> Self {
        self.lock_devices().insert(
            device_id,
            FakeDeviceState::Unavailable {
                reason: reason.into(),
            },
        );
        self
    }

    /// Returns the mute state for a mixer-capable available device, or `None`.
    pub fn is_muted(&self, device_id: &DeviceId) -> Option<bool> {
        let devices = self.lock_devices();
        match devices.get(device_id) {
            Some(FakeDeviceState::Available(dev)) => dev.mixer.as_ref().map(|m| m.muted),
            _ => None,
        }
    }

    /// Returns whether the PCM stream for `device_id` is currently open.
    pub fn is_open(&self, device_id: &DeviceId) -> bool {
        let devices = self.lock_devices();
        matches!(
            devices.get(device_id),
            Some(FakeDeviceState::Available(dev)) if dev.open
        )
    }

    /// Returns the total number of samples written to `device_id`.
    pub fn written_frames(&self, device_id: &DeviceId) -> usize {
        let devices = self.lock_devices();
        match devices.get(device_id) {
            Some(FakeDeviceState::Available(dev)) => dev.written_frames,
            _ => 0,
        }
    }

    fn lock_devices(&self) -> MutexGuard<'_, HashMap<DeviceId, FakeDeviceState>> {
        self.devices
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn unavailable_error(device_id: &DeviceId, reason: String) -> AudioError {
    AudioError::DeviceUnavailable {
        device_id: device_id.clone(),
        reason,
    }
}

fn get_available_mut<'a>(
    devices: &'a mut HashMap<DeviceId, FakeDeviceState>,
    device_id: &DeviceId,
) -> Result<&'a mut AvailableDevice, AudioError> {
    match devices.get_mut(device_id) {
        Some(FakeDeviceState::Available(dev)) => Ok(dev),
        Some(FakeDeviceState::Unavailable { reason }) => {
            Err(unavailable_error(device_id, reason.clone()))
        }
        None => Err(unavailable_error(
            device_id,
            "device not found".to_owned(),
        )),
    }
}

impl AlsaMixerPort for FakeAlsaBackend {
    fn get_volume(&self, device_id: &DeviceId) -> Result<u8, AudioError> {
        let mut devices = self.lock_devices();
        let dev = get_available_mut(&mut devices, device_id)?;
        let mixer = dev.mixer.as_ref().ok_or(AudioError::NoHardwareMixer)?;
        Ok(mixer.volume)
    }

    fn set_volume(&self, device_id: &DeviceId, volume: u8) -> Result<(), AudioError> {
        let mut devices = self.lock_devices();
        let dev = get_available_mut(&mut devices, device_id)?;
        let mixer = dev.mixer.as_mut().ok_or(AudioError::NoHardwareMixer)?;
        mixer.volume = volume.min(100);
        Ok(())
    }

    fn set_mute(&self, device_id: &DeviceId, muted: bool) -> Result<(), AudioError> {
        let mut devices = self.lock_devices();
        let dev = get_available_mut(&mut devices, device_id)?;
        let mixer = dev.mixer.as_mut().ok_or(AudioError::NoHardwareMixer)?;
        mixer.muted = muted;
        Ok(())
    }
}

impl AlsaPcmPort for FakeAlsaBackend {
    fn open(
        &self,
        device_id: &DeviceId,
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), AudioError> {
        let mut devices = self.lock_devices();
        let dev = get_available_mut(&mut devices, device_id)?;
        if sample_rate_hz == 0 || channels == 0 {
            return Err(AudioError::StreamFailed {
                reason: "sample_rate_hz and channels must be non-zero".to_owned(),
            });
        }
        dev.open = true;
        Ok(())
    }

    fn write_frames(&self, device_id: &DeviceId, frames: &[i16]) -> Result<usize, AudioError> {
        let mut devices = self.lock_devices();
        let dev = get_available_mut(&mut devices, device_id)?;
        if !dev.open {
            return Err(AudioError::StreamFailed {
                reason: format!("PCM device {} is not open", device_id.0),
            });
        }
        dev.written_frames = dev.written_frames.saturating_add(frames.len());
        Ok(frames.len())
    }

    fn close(&self, device_id: &DeviceId) -> Result<(), AudioError> {
        let mut devices = self.lock_devices();
        let dev = get_available_mut(&mut devices, device_id)?;
        dev.open = false;
        Ok(())
    }

    fn is_available(&self, device_id: &DeviceId) -> bool {
        let devices = self.lock_devices();
        matches!(devices.get(device_id), Some(FakeDeviceState::Available(_)))
    }
}

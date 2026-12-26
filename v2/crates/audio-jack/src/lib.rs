//! 3.5mm jack audio output backend built over `hal-alsa` ports.

use std::sync::Arc;

use audio::AudioOutput;
use contracts::common::DeviceId;
use contracts::os::{AudioError, AudioOutputKind, AudioRoute};
use hal_alsa::{AlsaMixerPort, AlsaPcmPort};

const DEFAULT_SAMPLE_RATE_HZ: u32 = 48_000;
const DEFAULT_CHANNELS: u16 = 2;

/// 3.5mm jack [`AudioOutput`] implementation delegating PCM and mixer I/O to `hal-alsa`.
pub struct JackAudioOutput<B> {
    backend: Arc<B>,
    device_id: DeviceId,
}

impl<B: AlsaMixerPort + AlsaPcmPort + Send + Sync> JackAudioOutput<B> {
    /// Creates a new jack output bound to `device_id` on `backend`.
    pub fn new(backend: Arc<B>, device_id: DeviceId) -> Self {
        Self { backend, device_id }
    }

    /// Writes interleaved PCM `i16` samples to the open ALSA PCM stream.
    pub fn write_frames(&mut self, frames: &[i16]) -> Result<usize, AudioError> {
        self.backend.write_frames(&self.device_id, frames)
    }

    /// Drains and closes the ALSA PCM stream for this jack device.
    pub fn drain(&mut self) -> Result<(), AudioError> {
        self.backend.close(&self.device_id)
    }
}

impl<B: AlsaMixerPort + AlsaPcmPort + Send + Sync> AudioOutput for JackAudioOutput<B> {
    fn route(&self) -> AudioRoute {
        AudioRoute {
            kind: AudioOutputKind::Jack,
            device_id: self.device_id.clone(),
            label: format!("Jack ({})", self.device_id.0),
        }
    }

    fn is_available(&self) -> bool {
        matches!(
            self.backend.get_volume(&self.device_id),
            Ok(_) | Err(AudioError::NoHardwareMixer)
        )
    }

    fn open(&mut self) -> Result<(), AudioError> {
        self.backend
            .open(&self.device_id, DEFAULT_SAMPLE_RATE_HZ, DEFAULT_CHANNELS)
    }

    fn set_volume(&mut self, volume: u8) -> Result<(), AudioError> {
        self.backend.set_volume(&self.device_id, volume)
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), AudioError> {
        self.backend.set_mute(&self.device_id, muted)
    }
}

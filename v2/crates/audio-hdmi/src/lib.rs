//! HDMI audio output backend implemented over [`hal_alsa::AlsaPcmPort`].

use std::sync::Arc;

use audio::AudioOutput;
use contracts::common::DeviceId;
use contracts::os::{AudioError, AudioOutputKind, AudioRoute};
use hal_alsa::AlsaPcmPort;

/// HDMI [`AudioOutput`] sink backed by an injected [`AlsaPcmPort`].
///
/// HDMI sinks typically lack a hardware mixer (`hw:vc4hdmi0`), so volume and
/// mute are applied in software before samples are submitted to the PCM port.
pub struct HdmiAudioOutput<P: AlsaPcmPort> {
    device_id: DeviceId,
    pcm: Arc<P>,
    sample_rate_hz: u32,
    channels: u16,
    volume: u8,
    muted: bool,
    open: bool,
}

impl<P: AlsaPcmPort> HdmiAudioOutput<P> {
    /// Creates a new HDMI audio output targeting `device_id`.
    pub fn new(device_id: DeviceId, pcm: Arc<P>, sample_rate_hz: u32, channels: u16) -> Self {
        Self {
            device_id,
            pcm,
            sample_rate_hz,
            channels,
            volume: 100,
            muted: false,
            open: false,
        }
    }

    /// Writes interleaved PCM `i16` samples to the open HDMI stream, applying
    /// software volume and mute gain.
    pub fn write_frames(&mut self, frames: &[i16]) -> Result<usize, AudioError> {
        if !self.open {
            return Err(AudioError::StreamFailed {
                reason: format!("HDMI PCM device {} is not open", self.device_id.0),
            });
        }

        if self.muted || self.volume == 0 {
            let silence = vec![0_i16; frames.len()];
            return self.pcm.write_frames(&self.device_id, &silence);
        }

        if self.volume >= 100 {
            return self.pcm.write_frames(&self.device_id, frames);
        }

        let gain = i32::from(self.volume);
        let scaled: Vec<i16> = frames
            .iter()
            .map(|&sample| ((i32::from(sample) * gain) / 100) as i16)
            .collect();
        self.pcm.write_frames(&self.device_id, &scaled)
    }

    /// Drains and closes the open HDMI PCM stream.
    pub fn drain(&mut self) -> Result<(), AudioError> {
        if !self.open {
            return Ok(());
        }
        self.pcm.close(&self.device_id)?;
        self.open = false;
        Ok(())
    }
}

impl<P: AlsaPcmPort> AudioOutput for HdmiAudioOutput<P> {
    fn route(&self) -> AudioRoute {
        AudioRoute {
            kind: AudioOutputKind::Hdmi,
            device_id: self.device_id.clone(),
            label: format!("HDMI ({})", self.device_id.0),
        }
    }

    fn is_available(&self) -> bool {
        self.pcm.is_available(&self.device_id)
    }

    fn open(&mut self) -> Result<(), AudioError> {
        self.pcm
            .open(&self.device_id, self.sample_rate_hz, self.channels)?;
        self.open = true;
        Ok(())
    }

    fn set_volume(&mut self, volume: u8) -> Result<(), AudioError> {
        self.volume = volume.min(100);
        Ok(())
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), AudioError> {
        self.muted = muted;
        Ok(())
    }
}

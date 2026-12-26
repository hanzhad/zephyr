//! Bluetooth A2DP audio output backend implemented over [`hal_bluetooth::BluetoothPort`].
//!
//! All BlueZ / D-Bus access stays behind `hal-bluetooth` (Law 3); this crate
//! depends only on `audio`, `contracts`, and `hal-bluetooth`.

use std::sync::Arc;

use audio::AudioOutput;
use contracts::common::DeviceId;
use contracts::os::{AudioError, AudioOutputKind, AudioRoute};
use hal_bluetooth::{A2dpSinkStatus, BluetoothPort, BtError};

/// Bluetooth A2DP [`AudioOutput`] sink backed by an injected [`BluetoothPort`].
///
/// Volume and mute state are tracked in software because A2DP sinks may not
/// expose a local hardware mixer.
pub struct BtAudioOutput<P: BluetoothPort> {
    device_id: DeviceId,
    address: String,
    bt: Arc<P>,
    volume: u8,
    muted: bool,
    open: bool,
}

impl<P: BluetoothPort> BtAudioOutput<P> {
    /// Creates a new Bluetooth A2DP audio output targeting `device_id` and `address`.
    pub fn new(device_id: DeviceId, address: impl Into<String>, bt: Arc<P>) -> Self {
        Self {
            device_id,
            address: address.into(),
            bt,
            volume: 100,
            muted: false,
            open: false,
        }
    }

    /// Writes interleaved PCM `i16` samples to the open Bluetooth A2DP sink.
    ///
    /// Returns [`AudioError::StreamFailed`] if called before [`Self::open`],
    /// and propagates disconnect or adapter errors from the underlying
    /// [`BluetoothPort`].
    pub fn write_frames(&mut self, frames: &[i16]) -> Result<usize, AudioError> {
        if !self.open {
            return Err(AudioError::StreamFailed {
                reason: format!("Bluetooth A2DP device {} is not open", self.device_id.0),
            });
        }

        self.ensure_ready()?;

        // Apply software volume/mute gain consistently with other mixerless backends.
        let processed = if self.muted || self.volume == 0 {
            vec![0_i16; frames.len()]
        } else if self.volume >= 100 {
            frames.to_vec()
        } else {
            let gain = i32::from(self.volume);
            frames
                .iter()
                .map(|&sample| ((i32::from(sample) * gain) / 100) as i16)
                .collect()
        };

        self.bt
            .write_a2dp_frames(&self.address, &processed)
            .map_err(|err| map_bt_error(&self.device_id, err))
    }

    /// Drains and closes the open Bluetooth A2DP stream.
    ///
    /// Calling `drain` before [`Self::open`] is a no-op.
    pub fn drain(&mut self) -> Result<(), AudioError> {
        if !self.open {
            return Ok(());
        }
        self.open = false;
        Ok(())
    }

    fn ensure_ready(&self) -> Result<(), AudioError> {
        match self.bt.a2dp_sink_status(&self.address) {
            Ok(A2dpSinkStatus::Ready) => Ok(()),
            Ok(status) => Err(AudioError::DeviceUnavailable {
                device_id: self.device_id.clone(),
                reason: format!(
                    "Bluetooth A2DP sink {} is not ready ({status:?})",
                    self.address
                ),
            }),
            Err(err) => Err(map_bt_error(&self.device_id, err)),
        }
    }
}

impl<P: BluetoothPort> AudioOutput for BtAudioOutput<P> {
    fn route(&self) -> AudioRoute {
        AudioRoute {
            kind: AudioOutputKind::Bluetooth,
            device_id: self.device_id.clone(),
            label: format!("Bluetooth ({})", self.address),
        }
    }

    fn is_available(&self) -> bool {
        matches!(
            self.bt.a2dp_sink_status(&self.address),
            Ok(A2dpSinkStatus::Ready)
        )
    }

    fn open(&mut self) -> Result<(), AudioError> {
        self.ensure_ready()?;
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

fn map_bt_error(device_id: &DeviceId, err: BtError) -> AudioError {
    match err {
        BtError::BusError { reason } => AudioError::StreamFailed { reason },
        other => AudioError::DeviceUnavailable {
            device_id: device_id.clone(),
            reason: other.to_string(),
        },
    }
}

//! Linux ALSA PCM/mixer backend and 440 Hz sine tone generator.

use std::sync::Arc;

use contracts::common::DeviceId;
use contracts::os::AudioError;

use crate::libasound::LazyLibAsoundSink;
use crate::{AlsaMixerPort, AlsaPcmPort};

const SINE_FREQ_HZ: f64 = 440.0;

/// Canonical Pi HDMI ALSA PCM candidate names.
pub const ALSA_HDMI_CANDIDATES: &[&str] = &["plughw:vc4hdmi", "plughw:vc4hdmi0"];

/// Canonical Pi 3.5mm jack ALSA device name.
pub const ALSA_JACK_DEVICE: &str = "hw:Headphones";

/// Generates mono 16-bit signed PCM samples for a 440 Hz sine tone.
/// Returns an empty `Vec` when `sample_rate == 0` or `duration_ms == 0`.
pub fn generate_sine_440hz_pcm(sample_rate: u32, duration_ms: u32, amplitude: i16) -> Vec<i16> {
    if sample_rate == 0 || duration_ms == 0 {
        return Vec::new();
    }

    let len = (u64::from(sample_rate) * u64::from(duration_ms) / 1000) as usize;
    let amp = f64::from(amplitude);
    let max_abs = amp.abs();
    let omega = 2.0 * std::f64::consts::PI * SINE_FREQ_HZ / f64::from(sample_rate);

    (0..len)
        .map(|i| (omega * i as f64).sin().mul_add(amp, 0.0).round().clamp(-max_abs, max_abs) as i16)
        .collect()
}

/// Injectable PCM sink used by [`LinuxAlsaBackend`] so offline tests
/// can observe PCM lifecycle calls without invoking external hardware.
pub trait AlsaPcmSink: Send + Sync {
    /// Opens a PCM stream for `device_name`.
    fn open(
        &self,
        device_name: &str,
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), AudioError>;

    /// Writes interleaved PCM `i16` samples to an open stream.
    fn write_frames(&self, device_name: &str, frames: &[i16]) -> Result<usize, AudioError>;

    /// Drains buffered PCM frames for `device_name`.
    fn drain(&self, device_name: &str) -> Result<(), AudioError>;

    /// Closes the PCM stream for `device_name`.
    fn close(&self, device_name: &str) -> Result<(), AudioError>;

    /// Reports whether `device_name` is currently available for playback.
    fn is_available(&self, _device_name: &str) -> bool {
        true
    }
}

/// Injectable mixer sink used by [`LinuxAlsaBackend`] so offline tests
/// can verify mixer calls without calling `libasound.so.2`.
pub trait AlsaMixerSink: Send + Sync {
    /// Returns the current device volume in `0..=100`.
    fn get_volume(&self, device_name: &str) -> Result<u8, AudioError>;

    /// Sets the device volume (already clamped to `0..=100`).
    fn set_volume(&self, device_name: &str, volume: u8) -> Result<(), AudioError>;

    /// Sets the device mute state.
    fn set_mute(&self, device_name: &str, muted: bool) -> Result<(), AudioError>;
}

/// Linux ALSA backend implementing [`AlsaPcmPort`] and [`AlsaMixerPort`]
/// over runtime `dlopen("libasound.so.2")`.
pub struct LinuxAlsaBackend {
    device_name: String,
    sink: Arc<dyn AlsaPcmSink>,
    mixer: Arc<dyn AlsaMixerSink>,
}

impl std::fmt::Debug for LinuxAlsaBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinuxAlsaBackend")
            .field("device_name", &self.device_name)
            .finish_non_exhaustive()
    }
}

impl LinuxAlsaBackend {
    /// Creates a backend targeting `device_name` using the runtime
    /// `dlopen("libasound.so.2")` PCM and mixer shim.
    pub fn new(device_name: impl Into<String>) -> Self {
        let shim = Arc::new(LazyLibAsoundSink::default());
        Self {
            device_name: device_name.into(),
            sink: Arc::clone(&shim) as Arc<dyn AlsaPcmSink>,
            mixer: shim as Arc<dyn AlsaMixerSink>,
        }
    }

    /// Creates a backend targeting `device_name` with an injectable [`AlsaPcmSink`].
    pub fn with_sink<S: AlsaPcmSink + 'static>(device_name: impl Into<String>, sink: Arc<S>) -> Self {
        Self {
            device_name: device_name.into(),
            sink,
            mixer: Arc::new(LazyLibAsoundSink::default()),
        }
    }

    /// Creates a backend targeting `device_name` with injectable PCM and mixer sinks.
    pub fn with_sinks<S: AlsaPcmSink + 'static, M: AlsaMixerSink + 'static>(
        device_name: impl Into<String>,
        sink: Arc<S>,
        mixer: Arc<M>,
    ) -> Self {
        Self {
            device_name: device_name.into(),
            sink,
            mixer,
        }
    }

    /// Returns the configured ALSA PCM device name.
    pub fn device_name(&self) -> &str {
        &self.device_name
    }
}

impl AlsaPcmPort for LinuxAlsaBackend {
    fn open(
        &self,
        _device_id: &DeviceId,
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), AudioError> {
        if sample_rate_hz == 0 || channels == 0 {
            return Err(AudioError::StreamFailed {
                reason: "sample_rate_hz and channels must be non-zero".to_owned(),
            });
        }
        self.sink.open(&self.device_name, sample_rate_hz, channels)
    }

    fn write_frames(&self, _device_id: &DeviceId, frames: &[i16]) -> Result<usize, AudioError> {
        self.sink.write_frames(&self.device_name, frames)
    }

    fn drain(&self, _device_id: &DeviceId) -> Result<(), AudioError> {
        self.sink.drain(&self.device_name)
    }

    fn close(&self, _device_id: &DeviceId) -> Result<(), AudioError> {
        self.sink.close(&self.device_name)
    }

    fn is_available(&self, _device_id: &DeviceId) -> bool {
        self.sink.is_available(&self.device_name)
    }
}

impl AlsaMixerPort for LinuxAlsaBackend {
    fn get_volume(&self, _device_id: &DeviceId) -> Result<u8, AudioError> {
        self.mixer.get_volume(&self.device_name)
    }

    fn set_volume(&self, _device_id: &DeviceId, volume: u8) -> Result<(), AudioError> {
        self.mixer.set_volume(&self.device_name, volume.min(100))
    }

    fn set_mute(&self, _device_id: &DeviceId, muted: bool) -> Result<(), AudioError> {
        self.mixer.set_mute(&self.device_name, muted)
    }
}

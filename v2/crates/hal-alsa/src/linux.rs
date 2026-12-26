//! Pure-`std` Linux ALSA PCM backend and 440 Hz sine tone generator.

use std::sync::{Arc, Mutex, MutexGuard};

use contracts::common::DeviceId;
use contracts::os::AudioError;

use crate::AlsaPcmPort;

const SINE_FREQ_HZ: f64 = 440.0;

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

/// Injectable sink/runner used by [`LinuxAlsaBackend`] so offline tests
/// can observe PCM lifecycle calls without invoking external hardware or binaries.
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
}

/// Linux ALSA PCM backend implementing [`AlsaPcmPort`].
pub struct LinuxAlsaBackend {
    device_name: String,
    sink: Arc<dyn AlsaPcmSink>,
}

impl std::fmt::Debug for LinuxAlsaBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinuxAlsaBackend")
            .field("device_name", &self.device_name)
            .finish_non_exhaustive()
    }
}

impl LinuxAlsaBackend {
    /// Creates a backend targeting `device_name` using the default `aplay` sink.
    pub fn new(device_name: impl Into<String>) -> Self {
        Self {
            device_name: device_name.into(),
            sink: Arc::new(AplaySink::default()),
        }
    }

    /// Creates a backend targeting `device_name` with an injectable [`AlsaPcmSink`].
    pub fn with_sink<S: AlsaPcmSink + 'static>(device_name: impl Into<String>, sink: Arc<S>) -> Self {
        Self {
            device_name: device_name.into(),
            sink,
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
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct AplaySink {
    child: Mutex<Option<std::process::Child>>,
}

#[cfg(target_os = "linux")]
impl AplaySink {
    fn lock_child(&self) -> MutexGuard<'_, Option<std::process::Child>> {
        self.child
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(target_os = "linux")]
impl Drop for AplaySink {
    fn drop(&mut self) {
        if let Some(mut child) = self.lock_child().take() {
            drop(child.stdin.take());
            let _ = child.wait();
        }
    }
}

#[cfg(target_os = "linux")]
impl AlsaPcmSink for AplaySink {
    fn open(
        &self,
        device_name: &str,
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), AudioError> {
        use std::process::{Command, Stdio};

        let mut slot = self.lock_child();
        if slot.is_some() {
            return Err(AudioError::StreamFailed {
                reason: format!("PCM device {device_name} is already open"),
            });
        }

        let child = Command::new("aplay")
            .args([
                "-q",
                "-D",
                device_name,
                "-f",
                "S16_LE",
                "-r",
                &sample_rate_hz.to_string(),
                "-c",
                &channels.to_string(),
                "-t",
                "raw",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| AudioError::DeviceUnavailable {
                device_id: DeviceId(device_name.to_owned()),
                reason: format!("failed to spawn aplay: {err}"),
            })?;

        *slot = Some(child);
        Ok(())
    }

    fn write_frames(&self, device_name: &str, frames: &[i16]) -> Result<usize, AudioError> {
        use std::io::Write;

        let mut slot = self.lock_child();
        let child = slot.as_mut().ok_or_else(|| AudioError::StreamFailed {
            reason: format!("PCM device {device_name} is not open"),
        })?;
        let stdin = child.stdin.as_mut().ok_or_else(|| AudioError::StreamFailed {
            reason: format!("PCM device {device_name} stdin is unavailable"),
        })?;

        let mut bytes = Vec::with_capacity(frames.len() * 2);
        for &sample in frames {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        stdin.write_all(&bytes).map_err(|err| AudioError::StreamFailed {
            reason: format!("failed to write PCM frames to aplay: {err}"),
        })?;

        Ok(frames.len())
    }

    fn drain(&self, device_name: &str) -> Result<(), AudioError> {
        let slot = self.lock_child();
        if slot.is_none() {
            return Err(AudioError::StreamFailed {
                reason: format!("PCM device {device_name} is not open"),
            });
        }
        Err(AudioError::StreamFailed {
            reason: format!(
                "non-closing drain is unsupported for aplay pipe sink on {device_name}; call close() to flush and wait"
            ),
        })
    }

    fn close(&self, device_name: &str) -> Result<(), AudioError> {
        let Some(mut child) = self.lock_child().take() else {
            return Ok(());
        };
        drop(child.stdin.take());
        let output = child.wait_with_output().map_err(|err| AudioError::StreamFailed {
            reason: format!("failed to wait for aplay on {device_name}: {err}"),
        })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let reason = if stderr.is_empty() {
                format!("aplay exited with status {}", output.status)
            } else {
                format!("aplay exited with status {}: {stderr}", output.status)
            };
            return Err(AudioError::StreamFailed { reason });
        }
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
#[derive(Default)]
struct AplaySink;

#[cfg(not(target_os = "linux"))]
impl AlsaPcmSink for AplaySink {
    fn open(
        &self,
        device_name: &str,
        _sample_rate_hz: u32,
        _channels: u16,
    ) -> Result<(), AudioError> {
        Err(AudioError::DeviceUnavailable {
            device_id: DeviceId(device_name.to_owned()),
            reason: "ALSA aplay sink is only supported on Linux".to_owned(),
        })
    }

    fn write_frames(&self, device_name: &str, _frames: &[i16]) -> Result<usize, AudioError> {
        Err(AudioError::DeviceUnavailable {
            device_id: DeviceId(device_name.to_owned()),
            reason: "ALSA aplay sink is only supported on Linux".to_owned(),
        })
    }

    fn drain(&self, device_name: &str) -> Result<(), AudioError> {
        Err(AudioError::DeviceUnavailable {
            device_id: DeviceId(device_name.to_owned()),
            reason: "ALSA aplay sink is only supported on Linux".to_owned(),
        })
    }

    fn close(&self, device_name: &str) -> Result<(), AudioError> {
        Err(AudioError::DeviceUnavailable {
            device_id: DeviceId(device_name.to_owned()),
            reason: "ALSA aplay sink is only supported on Linux".to_owned(),
        })
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn aplay_sink_drain_rejects_live_stream_instead_of_noop_flush() {
        let child = Command::new("sh")
            .args(["-c", "cat >/dev/null"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("stub process should spawn");

        let sink = AplaySink {
            child: Mutex::new(Some(child)),
        };

        let err = sink
            .drain("test-dev")
            .expect_err("non-closing drain on aplay pipe sink must not silently succeed");
        assert!(
            matches!(err, AudioError::StreamFailed { ref reason } if reason.contains("unsupported")),
            "expected StreamFailed mentioning unsupported, got {err:?}"
        );

        sink.close("test-dev")
            .expect("close should EOF-drain and reap stub process");

        let closed_err = sink
            .drain("test-dev")
            .expect_err("drain on closed sink must fail");
        assert!(
            matches!(closed_err, AudioError::StreamFailed { ref reason } if reason.contains("not open")),
            "expected StreamFailed mentioning not open, got {closed_err:?}"
        );
    }
}

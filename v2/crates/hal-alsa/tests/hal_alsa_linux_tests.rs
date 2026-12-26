//! Acceptance tests for `hal_alsa` Linux ALSA PCM backend and 440Hz sine tone generator.
//!
//! Expected public API additions to `hal_alsa`:
//!
//! ```rust
//! use std::sync::Arc;
//! use contracts::common::DeviceId;
//! use contracts::os::AudioError;
//!
//! /// Generates mono 16-bit signed PCM samples for a 440 Hz sine tone.
//! /// Returns an empty `Vec` when `sample_rate == 0` or `duration_ms == 0`.
//! pub fn generate_sine_440hz_pcm(sample_rate: u32, duration_ms: u32, amplitude: i16) -> Vec<i16>;
//!
//! /// Injectable sink/runner used by [`LinuxAlsaBackend`] so offline tests
//! /// can observe PCM lifecycle calls without invoking external hardware or binaries.
//! pub trait AlsaPcmSink: Send + Sync {
//!     fn open(&self, device_name: &str, sample_rate_hz: u32, channels: u16) -> Result<(), AudioError>;
//!     fn write_frames(&self, device_name: &str, frames: &[i16]) -> Result<usize, AudioError>;
//!     fn drain(&self, device_name: &str) -> Result<(), AudioError>;
//!     fn close(&self, device_name: &str) -> Result<(), AudioError>;
//! }
//!
//! /// Addition to [`AlsaPcmPort`] (with default `Ok(())` impl for compatibility):
//! /// fn drain(&self, _device_id: &DeviceId) -> Result<(), AudioError> { Ok(()) }
//!
//! /// Linux ALSA PCM backend implementing [`AlsaPcmPort`].
//! pub struct LinuxAlsaBackend { /* ... */ }
//!
//! impl LinuxAlsaBackend {
//!     pub fn new(device_name: impl Into<String>) -> Self;
//!     pub fn with_sink(device_name: impl Into<String>, sink: Arc<dyn AlsaPcmSink>) -> Self;
//!     pub fn device_name(&self) -> &str;
//! }
//! ```

use std::sync::{Arc, Mutex};

use contracts::common::DeviceId;
use contracts::os::AudioError;
use hal_alsa::{generate_sine_440hz_pcm, AlsaPcmPort, AlsaPcmSink, LinuxAlsaBackend};

fn dev(id: &str) -> DeviceId {
    DeviceId(id.to_owned())
}

fn assert_pcm_port<T: AlsaPcmPort + Send + Sync>() {}

#[derive(Default)]
struct RecordingSink {
    events: Mutex<Vec<String>>,
    captured_samples: Mutex<Vec<i16>>,
}

impl RecordingSink {
    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    fn captured_samples(&self) -> Vec<i16> {
        self.captured_samples.lock().unwrap().clone()
    }
}

impl AlsaPcmSink for RecordingSink {
    fn open(
        &self,
        device_name: &str,
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), AudioError> {
        self.events
            .lock()
            .unwrap()
            .push(format!("open:{device_name}:{sample_rate_hz}:{channels}"));
        Ok(())
    }

    fn write_frames(&self, device_name: &str, frames: &[i16]) -> Result<usize, AudioError> {
        self.events
            .lock()
            .unwrap()
            .push(format!("write:{device_name}:{}", frames.len()));
        self.captured_samples
            .lock()
            .unwrap()
            .extend_from_slice(frames);
        Ok(frames.len())
    }

    fn drain(&self, device_name: &str) -> Result<(), AudioError> {
        self.events
            .lock()
            .unwrap()
            .push(format!("drain:{device_name}"));
        Ok(())
    }

    fn close(&self, device_name: &str) -> Result<(), AudioError> {
        self.events
            .lock()
            .unwrap()
            .push(format!("close:{device_name}"));
        Ok(())
    }
}

struct FailingOpenSink {
    reason: String,
}

impl AlsaPcmSink for FailingOpenSink {
    fn open(
        &self,
        device_name: &str,
        _sample_rate_hz: u32,
        _channels: u16,
    ) -> Result<(), AudioError> {
        Err(AudioError::DeviceUnavailable {
            device_id: dev(device_name),
            reason: self.reason.clone(),
        })
    }

    fn write_frames(&self, _device_name: &str, _frames: &[i16]) -> Result<usize, AudioError> {
        unreachable!("write_frames should not be called when open failed")
    }

    fn drain(&self, _device_name: &str) -> Result<(), AudioError> {
        unreachable!("drain should not be called when open failed")
    }

    fn close(&self, _device_name: &str) -> Result<(), AudioError> {
        unreachable!("close should not be called when open failed")
    }
}

#[test]
fn generate_sine_440hz_produces_exact_sample_count_and_bounded_nonzero_energy() {
    for (sample_rate, duration_ms, amplitude) in [
        (48_000u32, 250u32, 12_000i16),
        (44_100u32, 100u32, 8_000i16),
    ] {
        let expected_len = (u64::from(sample_rate) * u64::from(duration_ms) / 1000) as usize;
        let samples = generate_sine_440hz_pcm(sample_rate, duration_ms, amplitude);

        assert_eq!(
            samples.len(),
            expected_len,
            "unexpected sample count for {sample_rate}Hz / {duration_ms}ms"
        );

        let mut energy: i64 = 0;
        for &s in &samples {
            assert!(
                (-amplitude..=amplitude).contains(&s),
                "sample {s} out of bounds [-{amplitude}, {amplitude}]"
            );
            energy = energy.saturating_add(i64::from(s) * i64::from(s));
        }

        assert!(
            energy > 0,
            "440Hz sine tone for {sample_rate}Hz / {duration_ms}ms must have non-zero energy"
        );
    }
}

#[test]
fn generate_sine_440hz_zero_duration_or_sample_rate_returns_empty() {
    assert!(generate_sine_440hz_pcm(48_000, 0, 10_000).is_empty());
    assert!(generate_sine_440hz_pcm(0, 250, 10_000).is_empty());
    assert!(generate_sine_440hz_pcm(0, 0, 10_000).is_empty());
}

#[test]
fn generate_sine_440hz_zero_amplitude_returns_silence_of_expected_length() {
    let samples = generate_sine_440hz_pcm(16_000, 50, 0);
    assert_eq!(samples.len(), 800);
    assert!(samples.iter().all(|&s| s == 0));
}

#[test]
fn linux_alsa_backend_satisfies_alsa_pcm_port_and_stores_device_name() {
    assert_pcm_port::<LinuxAlsaBackend>();
    let backend = LinuxAlsaBackend::new("plughw:Headphones");
    assert_eq!(backend.device_name(), "plughw:Headphones");
}

#[test]
fn linux_alsa_backend_open_write_drain_close_via_injected_sink() {
    let sink = Arc::new(RecordingSink::default());
    let backend = LinuxAlsaBackend::with_sink("plughw:Headphones", Arc::clone(&sink));
    let pcm: &dyn AlsaPcmPort = &backend;
    let dev_id = dev("plughw:Headphones");
    let tone = generate_sine_440hz_pcm(48_000, 50, 10_000);

    pcm.open(&dev_id, 48_000, 1)
        .expect("open via injected sink should succeed");
    let written = pcm
        .write_frames(&dev_id, &tone)
        .expect("write_frames via injected sink should succeed");
    assert_eq!(written, tone.len());
    pcm.drain(&dev_id)
        .expect("drain via injected sink should succeed");
    pcm.close(&dev_id)
        .expect("close via injected sink should succeed");

    assert_eq!(
        sink.events(),
        vec![
            "open:plughw:Headphones:48000:1".to_owned(),
            format!("write:plughw:Headphones:{}", tone.len()),
            "drain:plughw:Headphones".to_owned(),
            "close:plughw:Headphones".to_owned(),
        ]
    );
    assert_eq!(sink.captured_samples(), tone);
}

#[test]
fn linux_alsa_backend_rejects_zero_rate_or_channels() {
    let sink = Arc::new(RecordingSink::default());
    let backend = LinuxAlsaBackend::with_sink("hw:vc4hdmi0", Arc::clone(&sink));
    let dev_id = dev("hw:vc4hdmi0");

    let err_rate = backend
        .open(&dev_id, 0, 2)
        .expect_err("zero sample_rate_hz must fail");
    assert!(
        matches!(err_rate, AudioError::StreamFailed { .. }),
        "expected StreamFailed for zero sample rate, got {err_rate:?}"
    );

    let err_channels = backend
        .open(&dev_id, 48_000, 0)
        .expect_err("zero channels must fail");
    assert!(
        matches!(err_channels, AudioError::StreamFailed { .. }),
        "expected StreamFailed for zero channels, got {err_channels:?}"
    );

    assert!(
        sink.events().is_empty(),
        "invalid open parameters must not invoke the sink"
    );
}

#[test]
fn linux_alsa_backend_propagates_sink_error() {
    let sink = Arc::new(FailingOpenSink {
        reason: "device busy".to_owned(),
    });
    let backend = LinuxAlsaBackend::with_sink("plughw:USB", sink);
    let dev_id = dev("plughw:USB");

    let err = backend
        .open(&dev_id, 48_000, 2)
        .expect_err("sink open error must propagate");
    assert!(
        matches!(
            err,
            AudioError::DeviceUnavailable { ref reason, .. } if reason.contains("device busy")
        ),
        "expected DeviceUnavailable containing 'device busy', got {err:?}"
    );
}

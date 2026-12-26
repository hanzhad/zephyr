//! Acceptance tests for the HDMI `AudioOutput` backend (`audio-hdmi`).

use std::sync::{Arc, Mutex};

use audio::{AudioOutput, AudioRouter};
use audio_hdmi::HdmiAudioOutput;
use contracts::common::DeviceId;
use contracts::os::{AudioError, AudioOutputKind, OsEvent};
use hal_alsa::{AlsaPcmPort, FakeAlsaBackend};

#[derive(Default)]
struct RecordingState {
    open_calls: Vec<(DeviceId, u32, u16)>,
    written_batches: Vec<Vec<i16>>,
    close_calls: Vec<DeviceId>,
    fail_open: Option<AudioError>,
    fail_write: Option<AudioError>,
    fail_close: Option<AudioError>,
}

#[derive(Clone, Default)]
struct RecordingPcmPort {
    state: Arc<Mutex<RecordingState>>,
}

impl RecordingPcmPort {
    fn new() -> Self {
        Self::default()
    }

    fn with_open_error(self, err: AudioError) -> Self {
        self.state.lock().unwrap().fail_open = Some(err);
        self
    }

    fn with_write_error(self, err: AudioError) -> Self {
        self.state.lock().unwrap().fail_write = Some(err);
        self
    }

    fn with_close_error(self, err: AudioError) -> Self {
        self.state.lock().unwrap().fail_close = Some(err);
        self
    }

    fn open_calls(&self) -> Vec<(DeviceId, u32, u16)> {
        self.state.lock().unwrap().open_calls.clone()
    }

    fn written_samples(&self) -> Vec<i16> {
        self.state
            .lock()
            .unwrap()
            .written_batches
            .iter()
            .flat_map(|b| b.iter().copied())
            .collect()
    }

    fn close_calls(&self) -> Vec<DeviceId> {
        self.state.lock().unwrap().close_calls.clone()
    }
}

impl AlsaPcmPort for RecordingPcmPort {
    fn open(
        &self,
        device_id: &DeviceId,
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), AudioError> {
        let mut state = self.state.lock().unwrap();
        state
            .open_calls
            .push((device_id.clone(), sample_rate_hz, channels));
        if let Some(err) = state.fail_open.clone() {
            return Err(err);
        }
        Ok(())
    }

    fn write_frames(&self, _device_id: &DeviceId, frames: &[i16]) -> Result<usize, AudioError> {
        let mut state = self.state.lock().unwrap();
        if let Some(err) = state.fail_write.clone() {
            return Err(err);
        }
        state.written_batches.push(frames.to_vec());
        Ok(frames.len())
    }

    fn close(&self, device_id: &DeviceId) -> Result<(), AudioError> {
        let mut state = self.state.lock().unwrap();
        state.close_calls.push(device_id.clone());
        if let Some(err) = state.fail_close.clone() {
            return Err(err);
        }
        Ok(())
    }
}

fn hdmi_device() -> DeviceId {
    DeviceId("hw:vc4hdmi0".to_owned())
}

#[test]
fn route_reports_hdmi_kind_and_configured_device_id() {
    let device_id = hdmi_device();
    let backend = Arc::new(FakeAlsaBackend::new().with_mixerless_device(device_id.clone()));
    let output = HdmiAudioOutput::new(device_id.clone(), backend, 48_000, 2);

    let route = output.route();
    assert_eq!(route.kind, AudioOutputKind::Hdmi);
    assert_eq!(route.device_id, device_id);
    assert!(!route.label.is_empty());
    assert!(output.is_available());
}

#[test]
fn open_delegates_device_id_sample_rate_and_channels_to_pcm_port() {
    let device_id = hdmi_device();
    let port = Arc::new(RecordingPcmPort::new());
    let mut output = HdmiAudioOutput::new(device_id.clone(), port.clone(), 48_000, 2);

    output.open().expect("open should succeed");

    assert_eq!(port.open_calls(), vec![(device_id, 48_000, 2)]);
}

#[test]
fn open_propagates_unavailable_error_from_fake_alsa_backend() {
    let device_id = hdmi_device();
    let backend = Arc::new(
        FakeAlsaBackend::new().with_unavailable_device(device_id.clone(), "HDMI cable unplugged"),
    );
    let mut output = HdmiAudioOutput::new(device_id.clone(), backend, 48_000, 2);

    let err = output.open().expect_err("open should fail when unavailable");
    assert_eq!(
        err,
        AudioError::DeviceUnavailable {
            device_id,
            reason: "HDMI cable unplugged".to_owned(),
        }
    );
}

#[test]
fn write_frames_with_fake_backend_records_samples_after_open() {
    let device_id = hdmi_device();
    let backend = Arc::new(FakeAlsaBackend::new().with_mixerless_device(device_id.clone()));
    let mut output = HdmiAudioOutput::new(device_id.clone(), backend.clone(), 48_000, 2);

    output.open().expect("open should succeed");
    assert!(backend.is_open(&device_id));

    let samples = [1_000_i16, -1_000, 2_000, -2_000];
    let written = output.write_frames(&samples).expect("write should succeed");
    assert_eq!(written, samples.len());
    assert_eq!(backend.written_frames(&device_id), samples.len());
}

#[test]
fn write_frames_before_open_returns_stream_failed_error() {
    let device_id = hdmi_device();
    let backend = Arc::new(FakeAlsaBackend::new().with_mixerless_device(device_id));
    let mut output = HdmiAudioOutput::new(hdmi_device(), backend, 48_000, 2);

    let err = output
        .write_frames(&[100, -100])
        .expect_err("write before open should fail");
    assert!(matches!(err, AudioError::StreamFailed { .. }));
}

#[test]
fn volume_and_mute_control_software_gain_on_written_samples() {
    let device_id = hdmi_device();
    let port = Arc::new(RecordingPcmPort::new());
    let mut output = HdmiAudioOutput::new(device_id, port.clone(), 48_000, 2);
    output.open().expect("open should succeed");

    // Full volume (also verifies clamping above 100).
    output.set_volume(150).expect("set_volume should succeed");
    output
        .write_frames(&[1_000, -1_000])
        .expect("write at clamped max volume should succeed");
    assert_eq!(port.written_samples(), vec![1_000, -1_000]);

    // Zero volume produces silence.
    output.set_volume(0).expect("set_volume(0) should succeed");
    output
        .write_frames(&[1_000, -1_000])
        .expect("write at zero volume should succeed");
    assert_eq!(port.written_samples(), vec![1_000, -1_000, 0, 0]);

    // Restoring volume while muted still produces silence.
    output.set_volume(100).expect("set_volume(100) should succeed");
    output.set_muted(true).expect("set_muted(true) should succeed");
    output
        .write_frames(&[1_000, -1_000])
        .expect("write while muted should succeed");
    assert_eq!(port.written_samples(), vec![1_000, -1_000, 0, 0, 0, 0]);

    // Unmuting restores signal.
    output
        .set_muted(false)
        .expect("set_muted(false) should succeed");
    output
        .write_frames(&[500, -500])
        .expect("write after unmute should succeed");
    assert_eq!(
        port.written_samples(),
        vec![1_000, -1_000, 0, 0, 0, 0, 500, -500]
    );
}

#[test]
fn drain_succeeds_and_closes_open_stream() {
    let device_id = hdmi_device();
    let backend = Arc::new(FakeAlsaBackend::new().with_mixerless_device(device_id.clone()));
    let mut output = HdmiAudioOutput::new(device_id.clone(), backend.clone(), 48_000, 2);

    output.open().expect("open should succeed");
    output
        .write_frames(&[256, -256])
        .expect("write should succeed");
    output.drain().expect("drain should succeed");
    assert!(!backend.is_open(&device_id));
}

#[test]
fn write_and_open_and_drain_propagate_pcm_port_errors() {
    let device_id = hdmi_device();

    let open_err = AudioError::DeviceUnavailable {
        device_id: device_id.clone(),
        reason: "busy".to_owned(),
    };
    let mut open_fail = HdmiAudioOutput::new(
        device_id.clone(),
        Arc::new(RecordingPcmPort::new().with_open_error(open_err.clone())),
        48_000,
        2,
    );
    assert_eq!(open_fail.open().unwrap_err(), open_err);

    let write_err = AudioError::StreamFailed {
        reason: "xrun".to_owned(),
    };
    let mut write_fail = HdmiAudioOutput::new(
        device_id.clone(),
        Arc::new(RecordingPcmPort::new().with_write_error(write_err.clone())),
        48_000,
        2,
    );
    write_fail.open().expect("open should succeed");
    assert_eq!(write_fail.write_frames(&[1, 2]).unwrap_err(), write_err);

    let close_err = AudioError::StreamFailed {
        reason: "drain failed".to_owned(),
    };
    let port = Arc::new(RecordingPcmPort::new().with_close_error(close_err.clone()));
    let mut drain_fail = HdmiAudioOutput::new(device_id.clone(), port.clone(), 48_000, 2);
    drain_fail.open().expect("open should succeed");
    assert_eq!(drain_fail.drain().unwrap_err(), close_err);
    assert_eq!(port.close_calls(), vec![device_id]);
}

#[test]
fn audio_router_selects_hdmi_output_and_applies_cached_mixer_state() {
    let device_id = hdmi_device();
    let backend = Arc::new(FakeAlsaBackend::new().with_mixerless_device(device_id.clone()));
    let output: Box<dyn AudioOutput> = Box::new(HdmiAudioOutput::new(
        device_id.clone(),
        backend.clone(),
        48_000,
        2,
    ));

    let mut router = AudioRouter::new(vec![output]);
    router.set_volume(65).expect("cache volume");
    router.set_muted(false).expect("cache muted");

    let events = router.select_best().expect("select_best should pick HDMI");
    assert_eq!(events.len(), 1);
    assert!(matches!(
        &events[0],
        OsEvent::AudioRouteChanged { route, is_fallback: true }
            if route.kind == AudioOutputKind::Hdmi && route.device_id == device_id
    ));
    assert!(backend.is_open(&device_id));
}

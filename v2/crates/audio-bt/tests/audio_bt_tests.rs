//! Acceptance tests for the Bluetooth A2DP `AudioOutput` backend (`audio-bt`).
//!
//! Required dependencies in `v2/crates/audio-bt/Cargo.toml` (no direct `zbus`/BlueZ/`alsa` dep; Law 3):
//! ```toml
//! [dependencies]
//! audio = { path = "../audio" }
//! contracts = { path = "../contracts" }
//! hal-bluetooth = { path = "../hal-bluetooth" }
//! ```
//!
//! Expected public API exported from `audio_bt`:
//! ```ignore
//! use std::sync::Arc;
//! use audio::AudioOutput;
//! use contracts::common::DeviceId;
//! use contracts::os::{AudioError, AudioRoute};
//! use hal_bluetooth::BluetoothPort;
//!
//! pub struct BtAudioOutput<P: BluetoothPort> { /* ... */ }
//!
//! impl<P: BluetoothPort> BtAudioOutput<P> {
//!     pub fn new(device_id: DeviceId, address: impl Into<String>, bt: Arc<P>) -> Self;
//!     pub fn write_frames(&mut self, frames: &[i16]) -> Result<usize, AudioError>;
//!     pub fn drain(&mut self) -> Result<(), AudioError>;
//! }
//!
//! impl<P: BluetoothPort> AudioOutput for BtAudioOutput<P> {
//!     fn route(&self) -> AudioRoute;
//!     fn is_available(&self) -> bool;
//!     fn open(&mut self) -> Result<(), AudioError>;
//!     fn set_volume(&mut self, volume: u8) -> Result<(), AudioError>;
//!     fn set_muted(&mut self, muted: bool) -> Result<(), AudioError>;
//! }
//! ```

use std::sync::{Arc, Mutex};

use audio::{AudioOutput, AudioRouter};
use audio_bt::BtAudioOutput;
use contracts::common::DeviceId;
use contracts::os::{AudioError, AudioOutputKind, OsEvent};
use hal_bluetooth::{A2dpSinkStatus, BluetoothPort, BtDevice, BtError, FakeBluetoothAdapter};

const SPEAKER_ADDR: &str = "AA:BB:CC:DD:EE:01";

fn bt_device_id() -> DeviceId {
    DeviceId(format!("bt:{SPEAKER_ADDR}"))
}

fn a2dp_speaker(connected: bool) -> BtDevice {
    BtDevice {
        address: SPEAKER_ADDR.to_owned(),
        name: "Living Room Speaker".to_owned(),
        paired: true,
        connected,
        is_a2dp_sink: true,
    }
}

fn non_a2dp_device() -> BtDevice {
    BtDevice {
        address: "AA:BB:CC:DD:EE:02".to_owned(),
        name: "BLE Remote".to_owned(),
        paired: true,
        connected: true,
        is_a2dp_sink: false,
    }
}

fn assert_audio_output<T: AudioOutput + Send + Sync>() {}

/// Thread-safe wrapper around [`FakeBluetoothAdapter`] so tests can mutate
/// A2DP status or inject [`BtError`] values after constructing [`BtAudioOutput`].
#[derive(Clone)]
struct SharedBtPort {
    inner: Arc<Mutex<FakeBluetoothAdapter>>,
}

impl SharedBtPort {
    fn new(adapter: FakeBluetoothAdapter) -> Self {
        Self {
            inner: Arc::new(Mutex::new(adapter)),
        }
    }

    fn set_a2dp_status(&self, address: &str, status: A2dpSinkStatus) {
        self.inner.lock().unwrap().set_a2dp_status(address, status);
    }

    fn inject_error(&self, error: Option<BtError>) {
        self.inner.lock().unwrap().inject_error(error);
    }
}

impl BluetoothPort for SharedBtPort {
    fn scan(&mut self) -> Result<Vec<BtDevice>, BtError> {
        self.inner.lock().unwrap().scan()
    }

    fn list_paired(&self) -> Result<Vec<BtDevice>, BtError> {
        self.inner.lock().unwrap().list_paired()
    }

    fn connect(&mut self, address: &str) -> Result<(), BtError> {
        self.inner.lock().unwrap().connect(address)
    }

    fn disconnect(&mut self, address: &str) -> Result<(), BtError> {
        self.inner.lock().unwrap().disconnect(address)
    }

    fn a2dp_sink_status(&self, address: &str) -> Result<A2dpSinkStatus, BtError> {
        self.inner.lock().unwrap().a2dp_sink_status(address)
    }
}

#[test]
fn bt_audio_output_implements_audio_output_trait() {
    assert_audio_output::<BtAudioOutput<FakeBluetoothAdapter>>();
    assert_audio_output::<BtAudioOutput<SharedBtPort>>();
}

#[test]
fn route_reports_bluetooth_kind_and_configured_device_id() {
    let device_id = bt_device_id();
    let adapter = Arc::new(FakeBluetoothAdapter::new(vec![a2dp_speaker(true)]));
    let output = BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, adapter);

    let route = output.route();
    assert_eq!(route.kind, AudioOutputKind::Bluetooth);
    assert_eq!(route.device_id, device_id);
    assert!(!route.label.is_empty());
}

#[test]
fn is_available_reflects_a2dp_sink_status_and_errors() {
    let device_id = bt_device_id();

    let ready = Arc::new(FakeBluetoothAdapter::new(vec![a2dp_speaker(true)]));
    assert!(BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, ready).is_available());

    let disconnected = Arc::new(FakeBluetoothAdapter::new(vec![a2dp_speaker(false)]));
    assert!(!BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, disconnected).is_available());

    let mut connecting_adapter = FakeBluetoothAdapter::new(vec![a2dp_speaker(false)]);
    connecting_adapter.set_a2dp_status(SPEAKER_ADDR, A2dpSinkStatus::Connecting);
    assert!(
        !BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, Arc::new(connecting_adapter))
            .is_available()
    );

    let unavailable = Arc::new(FakeBluetoothAdapter::new(vec![non_a2dp_device()]));
    assert!(
        !BtAudioOutput::new(device_id.clone(), "AA:BB:CC:DD:EE:02", unavailable).is_available()
    );

    let missing = Arc::new(FakeBluetoothAdapter::new(vec![]));
    assert!(!BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, missing).is_available());

    let mut errored_adapter = FakeBluetoothAdapter::new(vec![a2dp_speaker(true)]);
    errored_adapter.inject_error(Some(BtError::AdapterUnavailable {
        reason: "adapter powered off".to_owned(),
    }));
    assert!(!BtAudioOutput::new(device_id, SPEAKER_ADDR, Arc::new(errored_adapter)).is_available());
}

#[test]
fn open_volume_mute_write_and_drain_succeed_when_a2dp_sink_is_ready() {
    let device_id = bt_device_id();
    let adapter = Arc::new(FakeBluetoothAdapter::new(vec![a2dp_speaker(true)]));
    let mut output = BtAudioOutput::new(device_id, SPEAKER_ADDR, adapter);

    output.open().expect("open should succeed when A2DP sink is Ready");
    output.set_volume(75).expect("set_volume(75) should succeed");
    output
        .set_volume(150)
        .expect("set_volume should clamp values above 100");
    output.set_muted(true).expect("set_muted(true) should succeed");

    let frames = [1_000_i16, -1_000, 2_000, -2_000];
    let written_muted = output
        .write_frames(&frames)
        .expect("write_frames while muted should succeed");
    assert_eq!(written_muted, frames.len());

    output
        .set_muted(false)
        .expect("set_muted(false) should succeed");
    let written = output
        .write_frames(&frames)
        .expect("write_frames should succeed when A2DP sink is Ready");
    assert_eq!(written, frames.len());

    output.drain().expect("drain should succeed");
}

#[test]
fn write_frames_before_open_returns_stream_failed_and_drain_is_ok() {
    let device_id = bt_device_id();
    let adapter = Arc::new(FakeBluetoothAdapter::new(vec![a2dp_speaker(true)]));
    let mut output = BtAudioOutput::new(device_id, SPEAKER_ADDR, adapter);

    output.drain().expect("drain before open should be a no-op");

    let err = output
        .write_frames(&[100_i16, -100])
        .expect_err("write_frames before open must fail");
    assert!(
        matches!(err, AudioError::StreamFailed { .. }),
        "expected StreamFailed, got {err:?}"
    );
}

#[test]
fn open_returns_device_unavailable_when_a2dp_sink_is_disconnected_or_unavailable() {
    let device_id = bt_device_id();

    let disconnected = Arc::new(FakeBluetoothAdapter::new(vec![a2dp_speaker(false)]));
    let mut out_disconnected =
        BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, disconnected);
    let err = out_disconnected
        .open()
        .expect_err("open must fail when A2DP sink is Disconnected");
    assert!(
        matches!(err, AudioError::DeviceUnavailable { device_id: ref id, .. } if *id == device_id),
        "expected DeviceUnavailable for {device_id:?}, got {err:?}"
    );

    let mut connecting_adapter = FakeBluetoothAdapter::new(vec![a2dp_speaker(false)]);
    connecting_adapter.set_a2dp_status(SPEAKER_ADDR, A2dpSinkStatus::Connecting);
    let mut out_connecting =
        BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, Arc::new(connecting_adapter));
    let err = out_connecting
        .open()
        .expect_err("open must fail when A2DP sink is Connecting");
    assert!(
        matches!(err, AudioError::DeviceUnavailable { device_id: ref id, .. } if *id == device_id),
        "expected DeviceUnavailable for {device_id:?}, got {err:?}"
    );

    let non_a2dp_id = DeviceId("bt:AA:BB:CC:DD:EE:02".to_owned());
    let unavailable = Arc::new(FakeBluetoothAdapter::new(vec![non_a2dp_device()]));
    let mut out_unavailable =
        BtAudioOutput::new(non_a2dp_id.clone(), "AA:BB:CC:DD:EE:02", unavailable);
    let err = out_unavailable
        .open()
        .expect_err("open must fail when A2DP sink is Unavailable");
    assert!(
        matches!(err, AudioError::DeviceUnavailable { device_id: ref id, .. } if *id == non_a2dp_id),
        "expected DeviceUnavailable for {non_a2dp_id:?}, got {err:?}"
    );
}

#[test]
fn open_propagates_bt_error_details() {
    let device_id = bt_device_id();

    let mut adapter_unavail = FakeBluetoothAdapter::new(vec![a2dp_speaker(true)]);
    adapter_unavail.inject_error(Some(BtError::AdapterUnavailable {
        reason: "hci0 missing".to_owned(),
    }));
    let err = BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, Arc::new(adapter_unavail))
        .open()
        .expect_err("open must propagate AdapterUnavailable");
    assert!(
        matches!(
            &err,
            AudioError::DeviceUnavailable { reason, .. } | AudioError::StreamFailed { reason }
                if reason.contains("hci0 missing")
        ),
        "expected error containing 'hci0 missing', got {err:?}"
    );

    let missing_adapter = Arc::new(FakeBluetoothAdapter::new(vec![]));
    let err = BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, missing_adapter)
        .open()
        .expect_err("open must propagate DeviceNotFound");
    assert!(
        matches!(
            &err,
            AudioError::DeviceUnavailable { reason, .. } | AudioError::StreamFailed { reason }
                if reason.contains(SPEAKER_ADDR)
        ),
        "expected error containing device address {SPEAKER_ADDR}, got {err:?}"
    );

    let mut bus_err_adapter = FakeBluetoothAdapter::new(vec![a2dp_speaker(true)]);
    bus_err_adapter.inject_error(Some(BtError::BusError {
        reason: "dbus disconnected".to_owned(),
    }));
    let err = BtAudioOutput::new(device_id, SPEAKER_ADDR, Arc::new(bus_err_adapter))
        .open()
        .expect_err("open must propagate BusError");
    assert!(
        matches!(
            &err,
            AudioError::DeviceUnavailable { reason, .. } | AudioError::StreamFailed { reason }
                if reason.contains("dbus disconnected")
        ),
        "expected error containing 'dbus disconnected', got {err:?}"
    );
}

#[test]
fn write_frames_returns_error_on_disconnect_or_bt_error_after_open() {
    let device_id = bt_device_id();
    let port = SharedBtPort::new(FakeBluetoothAdapter::new(vec![a2dp_speaker(true)]));
    let mut output = BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, Arc::new(port.clone()));

    output.open().expect("open should succeed when Ready");

    port.set_a2dp_status(SPEAKER_ADDR, A2dpSinkStatus::Disconnected);
    let err = output
        .write_frames(&[1_i16, 2, 3, 4])
        .expect_err("write_frames must fail after sink disconnects");
    assert!(
        matches!(err, AudioError::DeviceUnavailable { device_id: ref id, .. } if *id == device_id),
        "expected DeviceUnavailable after disconnect, got {err:?}"
    );

    port.set_a2dp_status(SPEAKER_ADDR, A2dpSinkStatus::Ready);
    port.inject_error(Some(BtError::BusError {
        reason: "pipe broken".to_owned(),
    }));
    let err = output
        .write_frames(&[1_i16, 2, 3, 4])
        .expect_err("write_frames must propagate BtError");
    assert!(
        matches!(
            &err,
            AudioError::DeviceUnavailable { reason, .. } | AudioError::StreamFailed { reason }
                if reason.contains("pipe broken")
        ),
        "expected error containing 'pipe broken', got {err:?}"
    );
}

#[test]
fn audio_router_selects_bluetooth_output_and_applies_cached_mixer_state() {
    let device_id = bt_device_id();
    let adapter = Arc::new(FakeBluetoothAdapter::new(vec![a2dp_speaker(true)]));
    let output: Box<dyn AudioOutput> =
        Box::new(BtAudioOutput::new(device_id.clone(), SPEAKER_ADDR, adapter));

    let mut router = AudioRouter::new(vec![output]);
    router.set_volume(60).expect("router caches volume");
    router.set_muted(false).expect("router caches mute");

    let events = router
        .select_best()
        .expect("select_best should pick Bluetooth output");
    assert_eq!(events.len(), 1);
    assert!(matches!(
        &events[0],
        OsEvent::AudioRouteChanged { route, is_fallback: true }
            if route.kind == AudioOutputKind::Bluetooth && route.device_id == device_id
    ));
}

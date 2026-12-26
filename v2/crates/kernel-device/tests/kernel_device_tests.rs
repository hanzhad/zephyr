//! Acceptance tests for `kernel-device` (`DeviceService`).
//!
//! Pure offline unit/integration tests using an in-memory `DevicePorts` fake.
//! No network, filesystem, OS FFI, or `#[ignore]` markers.

use std::cell::RefCell;
use std::rc::Rc;

use kernel_device::{
    AudioRouteInfo, AudioRouteKind, DeviceError, DevicePorts, DeviceService, NetworkSnapshot,
};

#[derive(Default)]
struct FakeState {
    volume_calls: Vec<u8>,
    mute_calls: Vec<bool>,
    route_calls: Vec<String>,
    network_calls: usize,

    volume_err: Option<DeviceError>,
    mute_err: Option<DeviceError>,
    route_err: Option<DeviceError>,
    network_err: Option<DeviceError>,

    route_result: Option<AudioRouteInfo>,
    network_result: NetworkSnapshot,
}

#[derive(Clone, Default)]
struct FakePorts {
    state: Rc<RefCell<FakeState>>,
}

impl FakePorts {
    fn new(network: NetworkSnapshot) -> Self {
        let state = FakeState {
            network_result: network,
            ..FakeState::default()
        };
        Self {
            state: Rc::new(RefCell::new(state)),
        }
    }

    fn set_route_result(&self, route: AudioRouteInfo) {
        self.state.borrow_mut().route_result = Some(route);
    }

    fn set_route_error(&self, err: DeviceError) {
        self.state.borrow_mut().route_err = Some(err);
    }

    fn set_volume_error(&self, err: DeviceError) {
        self.state.borrow_mut().volume_err = Some(err);
    }

    fn set_mute_error(&self, err: DeviceError) {
        self.state.borrow_mut().mute_err = Some(err);
    }

    fn set_network_result(&self, network: NetworkSnapshot) {
        self.state.borrow_mut().network_err = None;
        self.state.borrow_mut().network_result = network;
    }

    fn set_network_error(&self, err: DeviceError) {
        self.state.borrow_mut().network_err = Some(err);
    }

    fn volume_calls(&self) -> Vec<u8> {
        self.state.borrow().volume_calls.clone()
    }

    fn mute_calls(&self) -> Vec<bool> {
        self.state.borrow().mute_calls.clone()
    }

    fn route_calls(&self) -> Vec<String> {
        self.state.borrow().route_calls.clone()
    }
}

impl DevicePorts for FakePorts {
    fn apply_volume(&self, level_pct: u8) -> Result<(), DeviceError> {
        let mut st = self.state.borrow_mut();
        st.volume_calls.push(level_pct);
        if let Some(err) = st.volume_err.clone() {
            return Err(err);
        }
        Ok(())
    }

    fn apply_mute(&self, muted: bool) -> Result<(), DeviceError> {
        let mut st = self.state.borrow_mut();
        st.mute_calls.push(muted);
        if let Some(err) = st.mute_err.clone() {
            return Err(err);
        }
        Ok(())
    }

    fn select_audio_route(&self, device_id: &str) -> Result<AudioRouteInfo, DeviceError> {
        let mut st = self.state.borrow_mut();
        st.route_calls.push(device_id.to_owned());
        if let Some(err) = st.route_err.clone() {
            return Err(err);
        }
        st.route_result.clone().ok_or_else(|| {
            DeviceError::DeviceUnavailable {
                device_id: device_id.to_owned(),
                reason: "route not configured in fake".to_owned(),
            }
        })
    }

    fn network_status(&self) -> Result<NetworkSnapshot, DeviceError> {
        let mut st = self.state.borrow_mut();
        st.network_calls += 1;
        if let Some(err) = st.network_err.clone() {
            return Err(err);
        }
        Ok(st.network_result.clone())
    }
}

fn hdmi_route() -> AudioRouteInfo {
    AudioRouteInfo {
        kind: AudioRouteKind::Hdmi,
        device_id: "hdmi:0".to_owned(),
        label: "HDMI Audio".to_owned(),
    }
}

fn bt_route() -> AudioRouteInfo {
    AudioRouteInfo {
        kind: AudioRouteKind::Bluetooth,
        device_id: "bt:AA:BB".to_owned(),
        label: "Living Room Speaker".to_owned(),
    }
}

fn disconnected_network() -> NetworkSnapshot {
    NetworkSnapshot {
        connected: false,
        interface: None,
        ssid: None,
        signal_dbm: None,
    }
}

fn connected_wifi() -> NetworkSnapshot {
    NetworkSnapshot {
        connected: true,
        interface: Some("wlan0".to_owned()),
        ssid: Some("HomeNet".to_owned()),
        signal_dbm: Some(-52),
    }
}

#[test]
fn volume_is_clamped_to_0_100_and_forwarded_clamped() {
    let ports = FakePorts::new(disconnected_network());
    let mut svc = DeviceService::new(ports.clone(), hdmi_route());

    assert_eq!(svc.set_volume(0).unwrap(), 0);
    assert_eq!(svc.set_volume(65).unwrap(), 65);
    assert_eq!(svc.set_volume(100).unwrap(), 100);
    assert_eq!(svc.set_volume(101).unwrap(), 100);
    assert_eq!(svc.set_volume(u8::MAX).unwrap(), 100);

    assert_eq!(svc.snapshot().volume_pct, 100);
    assert_eq!(ports.volume_calls(), vec![0, 65, 100, 100, 100]);
}

#[test]
fn mute_and_toggle_mute_update_snapshot_and_forward_to_ports() {
    let ports = FakePorts::new(disconnected_network());
    let mut svc = DeviceService::new(ports.clone(), hdmi_route());

    assert!(!svc.snapshot().muted);
    assert!(svc.set_mute(true).unwrap());
    assert!(svc.snapshot().muted);

    assert!(!svc.toggle_mute().unwrap());
    assert!(!svc.snapshot().muted);

    assert!(svc.toggle_mute().unwrap());
    assert!(svc.snapshot().muted);

    assert_eq!(ports.mute_calls(), vec![true, false, true]);
}

#[test]
fn select_audio_route_switches_active_route_and_persists_preference() {
    let ports = FakePorts::new(disconnected_network());
    let target = bt_route();
    ports.set_route_result(target.clone());

    let mut svc = DeviceService::new(ports.clone(), hdmi_route());
    let selected = svc.select_audio_route("bt:AA:BB").unwrap();

    assert_eq!(selected, target);
    let snap = svc.snapshot();
    assert_eq!(snap.active_route, target);
    assert_eq!(snap.preferred_device_id.as_deref(), Some("bt:AA:BB"));
    assert!(!snap.is_fallback);
    assert_eq!(ports.route_calls(), vec!["bt:AA:BB".to_owned()]);
}

#[test]
fn audio_route_changed_updates_snapshot_without_competing_select_call() {
    let ports = FakePorts::new(disconnected_network());
    let mut svc = DeviceService::new(ports.clone(), hdmi_route());

    let fallback = AudioRouteInfo {
        kind: AudioRouteKind::Jack,
        device_id: "jack:0".to_owned(),
        label: "Analog Jack".to_owned(),
    };
    svc.on_audio_route_changed(fallback.clone(), true);

    let snap = svc.snapshot();
    assert_eq!(snap.active_route, fallback);
    assert!(snap.is_fallback);
    assert!(
        ports.route_calls().is_empty(),
        "kernel-device must not emit competing select_audio_route on route fallback"
    );
}

#[test]
fn refresh_network_status_updates_snapshot_across_transitions() {
    let ports = FakePorts::new(disconnected_network());
    let mut svc = DeviceService::new(ports.clone(), hdmi_route());

    let initial = svc.refresh_network_status().unwrap();
    assert!(!initial.connected);
    assert_eq!(svc.snapshot().network, disconnected_network());

    ports.set_network_result(connected_wifi());
    let online = svc.refresh_network_status().unwrap();
    assert_eq!(online, connected_wifi());
    assert_eq!(svc.snapshot().network, connected_wifi());

    ports.set_network_result(disconnected_network());
    let offline = svc.refresh_network_status().unwrap();
    assert!(!offline.connected);
    assert_eq!(svc.snapshot().network, disconnected_network());
}

#[test]
fn errors_propagate_cleanly_without_corrupting_prior_state() {
    let ports = FakePorts::new(connected_wifi());
    let initial_route = hdmi_route();
    let mut svc = DeviceService::new(ports.clone(), initial_route.clone());

    assert_eq!(svc.set_volume(40).unwrap(), 40);
    assert!(svc.set_mute(true).unwrap());
    assert_eq!(svc.refresh_network_status().unwrap(), connected_wifi());

    let vol_err = DeviceError::PortFailure {
        reason: "mixer offline".to_owned(),
    };
    ports.set_volume_error(vol_err.clone());
    assert_eq!(svc.set_volume(80), Err(vol_err));
    assert_eq!(svc.snapshot().volume_pct, 40);

    let mute_err = DeviceError::PortFailure {
        reason: "mute rejected".to_owned(),
    };
    ports.set_mute_error(mute_err.clone());
    assert_eq!(svc.set_mute(false), Err(mute_err));
    assert!(svc.snapshot().muted);

    let route_err = DeviceError::DeviceUnavailable {
        device_id: "bt:MISSING".to_owned(),
        reason: "not paired".to_owned(),
    };
    ports.set_route_error(route_err.clone());
    assert_eq!(svc.select_audio_route("bt:MISSING"), Err(route_err));
    assert_eq!(svc.snapshot().active_route, initial_route);
    assert_eq!(svc.snapshot().preferred_device_id, None);

    let net_err = DeviceError::NetworkUnavailable {
        reason: "wifi daemon down".to_owned(),
    };
    ports.set_network_error(net_err.clone());
    assert_eq!(svc.refresh_network_status(), Err(net_err));
    assert_eq!(svc.snapshot().network, connected_wifi());
}
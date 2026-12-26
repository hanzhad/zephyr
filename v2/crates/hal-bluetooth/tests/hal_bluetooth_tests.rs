//! Acceptance tests for Wave 2 `hal-bluetooth` adapter port and offline fake.
//!
//! `hal-bluetooth` is the sole crate permitted to wrap BlueZ / D-Bus (`zbus`).
//! These tests exercise `BluetoothPort`, `BtDevice`, `BtError`,
//! `A2dpSinkStatus`, and `FakeBluetoothAdapter` completely offline without
//! touching real D-Bus.

use std::error::Error;

use hal_bluetooth::{A2dpSinkStatus, BluetoothPort, BtDevice, BtError, FakeBluetoothAdapter};

fn assert_port_send_sync<T: BluetoothPort + Send + Sync>() {}

fn sample_speaker() -> BtDevice {
    BtDevice {
        address: "AA:BB:CC:DD:EE:01".to_string(),
        name: "Living Room Speaker".to_string(),
        paired: true,
        connected: false,
        is_a2dp_sink: true,
    }
}

fn sample_headphones() -> BtDevice {
    BtDevice {
        address: "AA:BB:CC:DD:EE:02".to_string(),
        name: "Studio Headphones".to_string(),
        paired: true,
        connected: true,
        is_a2dp_sink: true,
    }
}

fn sample_unpaired_remote() -> BtDevice {
    BtDevice {
        address: "AA:BB:CC:DD:EE:03".to_string(),
        name: "BLE Remote".to_string(),
        paired: false,
        connected: false,
        is_a2dp_sink: false,
    }
}

#[test]
fn bluetooth_port_is_send_sync_and_object_safe() {
    assert_port_send_sync::<FakeBluetoothAdapter>();

    let mut adapter = FakeBluetoothAdapter::new(vec![sample_speaker()]);
    let port: &mut dyn BluetoothPort = &mut adapter;

    let scanned = port.scan().expect("offline scan should succeed");
    assert_eq!(scanned.len(), 1);
    assert_eq!(scanned[0].address, "AA:BB:CC:DD:EE:01");
}

#[test]
fn scan_returns_all_discovered_devices_offline() {
    let devices = vec![
        sample_speaker(),
        sample_headphones(),
        sample_unpaired_remote(),
    ];
    let mut adapter = FakeBluetoothAdapter::new(devices.clone());

    let scanned = adapter.scan().expect("scan should return fixture devices");
    assert_eq!(scanned, devices);
}

#[test]
fn list_paired_filters_to_paired_devices_only() {
    let speaker = sample_speaker();
    let headphones = sample_headphones();
    let remote = sample_unpaired_remote();
    let adapter = FakeBluetoothAdapter::new(vec![speaker.clone(), headphones.clone(), remote]);

    let paired = adapter
        .list_paired()
        .expect("list_paired should return paired devices");
    assert_eq!(paired, vec![speaker, headphones]);
    assert!(paired.iter().all(|d| d.paired));
}

#[test]
fn connect_and_disconnect_toggle_device_and_a2dp_state() {
    let mut adapter = FakeBluetoothAdapter::new(vec![sample_speaker()]);
    let addr = "AA:BB:CC:DD:EE:01";

    assert_eq!(
        adapter
            .a2dp_sink_status(addr)
            .expect("initial status should succeed"),
        A2dpSinkStatus::Disconnected
    );

    adapter.connect(addr).expect("connect should succeed");
    let after_connect = adapter.list_paired().expect("list_paired after connect");
    assert!(after_connect[0].connected);
    assert_eq!(
        adapter
            .a2dp_sink_status(addr)
            .expect("status after connect should succeed"),
        A2dpSinkStatus::Ready
    );

    adapter.disconnect(addr).expect("disconnect should succeed");
    let after_disconnect = adapter
        .list_paired()
        .expect("list_paired after disconnect");
    assert!(!after_disconnect[0].connected);
    assert_eq!(
        adapter
            .a2dp_sink_status(addr)
            .expect("status after disconnect should succeed"),
        A2dpSinkStatus::Disconnected
    );
}

#[test]
fn a2dp_sink_status_reports_unavailable_for_non_a2dp_device() {
    let adapter = FakeBluetoothAdapter::new(vec![sample_unpaired_remote()]);

    let status = adapter
        .a2dp_sink_status("AA:BB:CC:DD:EE:03")
        .expect("status query for known non-A2DP device should succeed");
    assert_eq!(status, A2dpSinkStatus::Unavailable);
}

#[test]
fn a2dp_sink_status_override_reports_connecting_and_ready() {
    let mut adapter = FakeBluetoothAdapter::new(vec![sample_speaker()]);
    let addr = "AA:BB:CC:DD:EE:01";

    adapter.set_a2dp_status(addr, A2dpSinkStatus::Connecting);
    assert_eq!(
        adapter.a2dp_sink_status(addr).expect("connecting status"),
        A2dpSinkStatus::Connecting
    );

    adapter.set_a2dp_status(addr, A2dpSinkStatus::Ready);
    assert_eq!(
        adapter.a2dp_sink_status(addr).expect("ready status"),
        A2dpSinkStatus::Ready
    );

    adapter.set_a2dp_status(addr, A2dpSinkStatus::Disconnected);
    assert_eq!(
        adapter.a2dp_sink_status(addr).expect("disconnected status"),
        A2dpSinkStatus::Disconnected
    );
}

#[test]
fn unknown_address_returns_device_not_found() {
    let mut adapter = FakeBluetoothAdapter::new(vec![sample_speaker()]);
    let missing = "FF:FF:FF:FF:FF:FF";
    let expected = BtError::DeviceNotFound {
        address: missing.to_string(),
    };

    assert_eq!(adapter.connect(missing), Err(expected.clone()));
    assert_eq!(adapter.disconnect(missing), Err(expected.clone()));
    assert_eq!(adapter.a2dp_sink_status(missing), Err(expected));
}

#[test]
fn injected_error_propagates_across_port_operations_and_clears() {
    let mut adapter = FakeBluetoothAdapter::new(vec![sample_speaker()]);
    let err = BtError::AdapterUnavailable {
        reason: "bluez service offline".to_string(),
    };

    adapter.inject_error(Some(err.clone()));

    assert_eq!(adapter.scan(), Err(err.clone()));
    assert_eq!(adapter.list_paired(), Err(err.clone()));
    assert_eq!(adapter.connect("AA:BB:CC:DD:EE:01"), Err(err.clone()));
    assert_eq!(adapter.disconnect("AA:BB:CC:DD:EE:01"), Err(err.clone()));
    assert_eq!(
        adapter.a2dp_sink_status("AA:BB:CC:DD:EE:01"),
        Err(err)
    );

    adapter.inject_error(None);
    assert_eq!(adapter.list_paired().expect("error cleared").len(), 1);
}

#[test]
fn bt_error_implements_display_and_std_error() {
    let errors = [
        BtError::AdapterUnavailable {
            reason: "no adapter".to_string(),
        },
        BtError::DeviceNotFound {
            address: "AA:BB:CC:DD:EE:99".to_string(),
        },
        BtError::ConnectionFailed {
            address: "AA:BB:CC:DD:EE:01".to_string(),
            reason: "timeout".to_string(),
        },
        BtError::DisconnectFailed {
            address: "AA:BB:CC:DD:EE:01".to_string(),
            reason: "busy".to_string(),
        },
        BtError::BusError {
            reason: "dbus closed".to_string(),
        },
    ];

    for err in &errors {
        let dyn_err: &dyn Error = err;
        assert!(
            !dyn_err.to_string().is_empty(),
            "expected non-empty Display output for {err:?}"
        );
    }
}

#[test]
fn bt_device_and_bt_error_support_clone_debug_and_eq() {
    let a = sample_speaker();
    let b = a.clone();
    assert_eq!(a, b);
    assert!(!format!("{a:?}").is_empty());

    let c = sample_headphones();
    assert_ne!(a, c);

    let err_a = BtError::BusError {
        reason: "permission denied".to_string(),
    };
    let err_b = err_a.clone();
    assert_eq!(err_a, err_b);
    assert!(!format!("{err_a:?}").is_empty());
}

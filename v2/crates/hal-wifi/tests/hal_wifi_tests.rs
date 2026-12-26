//! Acceptance tests for Wave 1A `hal-wifi` read-only network status contract.

use hal_wifi::{parse_operstate, FakeWifiStatus, NetworkStatus, WifiStatusPort};

fn assert_port_send_sync<T: WifiStatusPort + Send + Sync>() {}

#[test]
fn parse_operstate_up_with_whitespace_returns_true() {
    assert!(parse_operstate("up"));
    assert!(parse_operstate("up\n"));
    assert!(parse_operstate("  up\r\n"));
}

#[test]
fn parse_operstate_non_up_states_return_false() {
    for raw in [
        "down",
        "down\n",
        "dormant",
        "lowerlayerdown",
        "notpresent",
        "testing",
        "unknown",
        "",
        "   \n",
        "invalid",
        "UP",
    ] {
        assert!(
            !parse_operstate(raw),
            "expected parse_operstate({raw:?}) to be false"
        );
    }
}

#[test]
fn fake_wifi_status_reports_connected_fields() {
    let expected = NetworkStatus::Connected {
        interface: "wlan0".to_string(),
        ssid: Some("ZephyrHome".to_string()),
        signal_dbm: Some(-52),
    };
    let fake = FakeWifiStatus::new(expected.clone());
    assert_eq!(fake.status(), expected);

    match fake.status() {
        NetworkStatus::Connected {
            interface,
            ssid,
            signal_dbm,
        } => {
            assert_eq!(interface, "wlan0");
            assert_eq!(ssid.as_deref(), Some("ZephyrHome"));
            assert_eq!(signal_dbm, Some(-52));
        }
        other => panic!("expected Connected, got {other:?}"),
    }
}

#[test]
fn fake_wifi_status_reports_disconnected_with_and_without_interface() {
    let with_iface = FakeWifiStatus::new(NetworkStatus::Disconnected {
        interface: Some("wlan0".to_string()),
    });
    assert_eq!(
        with_iface.status(),
        NetworkStatus::Disconnected {
            interface: Some("wlan0".to_string()),
        }
    );

    let without_iface = FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None });
    assert_eq!(
        without_iface.status(),
        NetworkStatus::Disconnected { interface: None }
    );
}

#[test]
fn wifi_status_port_is_read_only_and_object_safe() {
    assert_port_send_sync::<FakeWifiStatus>();

    let status = NetworkStatus::Connected {
        interface: "eth0".to_string(),
        ssid: None,
        signal_dbm: None,
    };
    let fake = FakeWifiStatus::new(status.clone());
    let port: &dyn WifiStatusPort = &fake;

    // Repeated read-only calls return the exact same snapshot.
    assert_eq!(port.status(), status);
    assert_eq!(port.status(), status);
}

#[test]
fn fake_wifi_status_set_status_updates_snapshot() {
    let mut fake = FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None });
    assert_eq!(
        fake.status(),
        NetworkStatus::Disconnected { interface: None }
    );

    let connected = NetworkStatus::Connected {
        interface: "wlan0".to_string(),
        ssid: Some("LivingRoom-5G".to_string()),
        signal_dbm: Some(-61),
    };
    fake.set_status(connected.clone());
    assert_eq!(fake.status(), connected);

    let dropped = NetworkStatus::Disconnected {
        interface: Some("wlan0".to_string()),
    };
    fake.set_status(dropped.clone());
    assert_eq!(fake.status(), dropped);
}

#[test]
fn network_status_supports_clone_debug_and_eq() {
    let a = NetworkStatus::Connected {
        interface: "wlan0".to_string(),
        ssid: Some("Studio".to_string()),
        signal_dbm: Some(-45),
    };
    let b = a.clone();
    assert_eq!(a, b);
    assert!(!format!("{a:?}").is_empty());

    let c = NetworkStatus::Connected {
        interface: "wlan0".to_string(),
        ssid: Some("Studio".to_string()),
        signal_dbm: Some(-78),
    };
    assert_ne!(a, c);
}

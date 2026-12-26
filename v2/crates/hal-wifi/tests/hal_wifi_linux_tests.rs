//! Acceptance tests for Phase 2B `hal-wifi` Linux sysfs driver.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use hal_wifi::{LinuxWifiStatus, NetworkStatus, WifiStatusPort};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempSysfs {
    root: PathBuf,
}

impl TempSysfs {
    fn new(prefix: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "zephyr-hal-wifi-linux-{prefix}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create temp sysfs root");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }

    fn write_operstate(&self, iface: &str, state: &str) {
        let iface_dir = self.root.join(iface);
        fs::create_dir_all(&iface_dir).expect("create iface dir");
        fs::write(iface_dir.join("operstate"), state).expect("write operstate");
    }
}

impl Drop for TempSysfs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn assert_port_send_sync<T: WifiStatusPort + Send + Sync>() {}

#[test]
fn linux_wifi_status_wlan0_up_returns_connected() {
    let sysfs = TempSysfs::new("wlan0-up");
    sysfs.write_operstate("wlan0", "up\n");

    let wifi = LinuxWifiStatus::new(sysfs.path());
    match wifi.status() {
        NetworkStatus::Connected { interface, .. } => {
            assert_eq!(interface, "wlan0");
        }
        other => panic!("expected Connected on wlan0, got {other:?}"),
    }
}

#[test]
fn linux_wifi_status_prefers_wlan0_when_both_up() {
    let sysfs = TempSysfs::new("both-up");
    sysfs.write_operstate("wlan0", "up\n");
    sysfs.write_operstate("eth0", "up\n");

    let wifi = LinuxWifiStatus::new(sysfs.path());
    match wifi.status() {
        NetworkStatus::Connected { interface, .. } => {
            assert_eq!(interface, "wlan0");
        }
        other => panic!("expected Connected preferring wlan0, got {other:?}"),
    }
}

#[test]
fn linux_wifi_status_wlan0_down_falls_back_to_eth0_up() {
    let sysfs = TempSysfs::new("fallback-eth0");
    sysfs.write_operstate("wlan0", "down\n");
    sysfs.write_operstate("eth0", "up\n");

    let wifi = LinuxWifiStatus::new(sysfs.path());
    match wifi.status() {
        NetworkStatus::Connected { interface, .. } => {
            assert_eq!(interface, "eth0");
        }
        other => panic!("expected fallback Connected on eth0, got {other:?}"),
    }
}

#[test]
fn linux_wifi_status_both_down_returns_disconnected() {
    let sysfs = TempSysfs::new("both-down");
    sysfs.write_operstate("wlan0", "down\n");
    sysfs.write_operstate("eth0", "down\n");

    let wifi = LinuxWifiStatus::new(sysfs.path());
    match wifi.status() {
        NetworkStatus::Disconnected { .. } => {}
        other => panic!("expected Disconnected when both interfaces are down, got {other:?}"),
    }
}

#[test]
fn linux_wifi_status_missing_dir_returns_disconnected_none() {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let missing = std::env::temp_dir().join(format!(
        "zephyr-hal-wifi-linux-missing-{}-{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&missing);

    let wifi = LinuxWifiStatus::new(&missing);
    assert_eq!(
        wifi.status(),
        NetworkStatus::Disconnected { interface: None }
    );
}

#[test]
fn linux_wifi_status_unknown_operstate_returns_disconnected_none() {
    let sysfs = TempSysfs::new("unknown-operstate");
    sysfs.write_operstate("wlan0", "unknown\n");

    let wifi = LinuxWifiStatus::new(sysfs.path());
    assert_eq!(
        wifi.status(),
        NetworkStatus::Disconnected { interface: None }
    );
}

#[test]
fn linux_wifi_status_default_linux_constructor_exists_and_implements_port() {
    assert_port_send_sync::<LinuxWifiStatus>();

    let wifi: LinuxWifiStatus = LinuxWifiStatus::default_linux();
    let _port: &dyn WifiStatusPort = &wifi;
}

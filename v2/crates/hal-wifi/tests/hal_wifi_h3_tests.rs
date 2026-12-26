//! Acceptance tests for Wave 1 slice H3 (`hal-wifi` wireless enrichment).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use hal_wifi::{parse_proc_net_wireless, LinuxWifiStatus, NetworkStatus, WifiProbe, WifiStatusPort};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempSysfs {
    root: PathBuf,
}

impl TempSysfs {
    fn new(label: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "v2-hal-wifi-h3-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create temp sysfs root");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }

    fn write_interface(&self, iface: &str, operstate: &str, wireless: bool) {
        let iface_dir = self.root.join(iface);
        fs::create_dir_all(&iface_dir).expect("create iface dir");
        fs::write(iface_dir.join("operstate"), operstate).expect("write operstate");
        if wireless {
            fs::create_dir_all(iface_dir.join("wireless")).expect("create wireless dir");
        }
    }
}

impl Drop for TempSysfs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[derive(Clone)]
struct RecordingProbe {
    ssid: Option<String>,
    signal_dbm: Option<i32>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl RecordingProbe {
    fn new(ssid: Option<&str>, signal_dbm: Option<i32>) -> Self {
        Self {
            ssid: ssid.map(ToString::to_string),
            signal_dbm,
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn recorded_calls(&self) -> Vec<String> {
        self.calls.lock().expect("probe calls lock").clone()
    }
}

impl WifiProbe for RecordingProbe {
    fn ssid(&self, iface: &str) -> Option<String> {
        self.calls
            .lock()
            .expect("probe calls lock")
            .push(format!("ssid:{iface}"));
        self.ssid.clone()
    }

    fn signal_dbm(&self, iface: &str) -> Option<i32> {
        self.calls
            .lock()
            .expect("probe calls lock")
            .push(format!("signal:{iface}"));
        self.signal_dbm
    }
}

fn assert_send_sync_port<T: WifiStatusPort + Send + Sync>() {}

const SAMPLE_PROC_NET_WIRELESS: &str = "\
Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22
 wlan0: 0000   58.  -52.  -256        0      0      0      0      0        0
 wlan1: 0000   41.  -69.  -256        0      0      0      0      0        0
";

#[test]
fn parse_proc_net_wireless_extracts_negative_dbm_with_trailing_dot() {
    assert_eq!(
        parse_proc_net_wireless(SAMPLE_PROC_NET_WIRELESS, "wlan0"),
        Some(-52)
    );
    assert_eq!(
        parse_proc_net_wireless(SAMPLE_PROC_NET_WIRELESS, "wlan1"),
        Some(-69)
    );
}

#[test]
fn parse_proc_net_wireless_handles_integer_level_without_trailing_dot() {
    let content = "\
Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22
wlp2s0: 0000   63   -47   -96         0      0      0      0      0        0
";
    assert_eq!(parse_proc_net_wireless(content, "wlp2s0"), Some(-47));
}

#[test]
fn parse_proc_net_wireless_returns_none_for_missing_and_ethernet_interfaces() {
    assert_eq!(
        parse_proc_net_wireless(SAMPLE_PROC_NET_WIRELESS, "eth0"),
        None
    );
    assert_eq!(
        parse_proc_net_wireless(SAMPLE_PROC_NET_WIRELESS, "enp0s3"),
        None
    );
    assert_eq!(
        parse_proc_net_wireless(SAMPLE_PROC_NET_WIRELESS, "wlan2"),
        None
    );
    assert_eq!(
        parse_proc_net_wireless(SAMPLE_PROC_NET_WIRELESS, "wlan"),
        None
    );
}

#[test]
fn parse_proc_net_wireless_returns_none_for_empty_header_or_malformed_lines() {
    assert_eq!(parse_proc_net_wireless("", "wlan0"), None);

    let header_only = "\
Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22
";
    assert_eq!(parse_proc_net_wireless(header_only, "wlan0"), None);

    let malformed = "\
Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22
 wlan0: 0000   58.  bad.  -256
";
    assert_eq!(parse_proc_net_wireless(malformed, "wlan0"), None);
}

#[test]
fn linux_wifi_status_with_probe_enriches_wireless_interface() {
    assert_send_sync_port::<LinuxWifiStatus>();

    let sysfs = TempSysfs::new("wireless-enriched");
    sysfs.write_interface("wlan0", "up\n", true);
    let probe = RecordingProbe::new(Some("HomeNet-5G"), Some(-54));

    let wifi = LinuxWifiStatus::with_probe(sysfs.path(), probe.clone());
    assert_eq!(
        wifi.status(),
        NetworkStatus::Connected {
            interface: "wlan0".to_string(),
            ssid: Some("HomeNet-5G".to_string()),
            signal_dbm: Some(-54),
        }
    );
    assert_eq!(
        probe.recorded_calls(),
        vec!["ssid:wlan0".to_string(), "signal:wlan0".to_string()]
    );
}

#[test]
fn linux_wifi_status_with_probe_enriches_non_preferred_wireless_interface() {
    let sysfs = TempSysfs::new("wlp2s0-enriched");
    sysfs.write_interface("wlp2s0", "up\n", true);
    let probe = RecordingProbe::new(Some("LivingRoom"), Some(-68));

    let wifi = LinuxWifiStatus::with_probe(sysfs.path(), probe);
    assert_eq!(
        wifi.status(),
        NetworkStatus::Connected {
            interface: "wlp2s0".to_string(),
            ssid: Some("LivingRoom".to_string()),
            signal_dbm: Some(-68),
        }
    );
}

#[test]
fn linux_wifi_status_with_probe_preserves_partial_wireless_metadata() {
    let sysfs = TempSysfs::new("wireless-partial");
    sysfs.write_interface("wlan0", "up\n", true);
    let probe = RecordingProbe::new(None, Some(-71));

    let wifi = LinuxWifiStatus::with_probe(sysfs.path(), probe);
    assert_eq!(
        wifi.status(),
        NetworkStatus::Connected {
            interface: "wlan0".to_string(),
            ssid: None,
            signal_dbm: Some(-71),
        }
    );
}

#[test]
fn linux_wifi_status_with_probe_keeps_ethernet_metadata_none() {
    let sysfs = TempSysfs::new("ethernet-none");
    sysfs.write_interface("wlan0", "down\n", true);
    sysfs.write_interface("eth0", "up\n", false);
    let probe = RecordingProbe::new(Some("ShouldNotBeUsed"), Some(-40));

    let wifi = LinuxWifiStatus::with_probe(sysfs.path(), probe.clone());
    assert_eq!(
        wifi.status(),
        NetworkStatus::Connected {
            interface: "eth0".to_string(),
            ssid: None,
            signal_dbm: None,
        }
    );
    assert!(
        probe.recorded_calls().is_empty(),
        "wireless probe should not be called for ethernet interface eth0"
    );
}

#[test]
fn linux_wifi_status_with_probe_disconnected_does_not_query_probe() {
    let sysfs = TempSysfs::new("disconnected");
    sysfs.write_interface("wlan0", "down\n", true);
    sysfs.write_interface("eth0", "down\n", false);
    let probe = RecordingProbe::new(Some("Unused"), Some(-50));

    let wifi = LinuxWifiStatus::with_probe(sysfs.path(), probe.clone());
    assert_eq!(
        wifi.status(),
        NetworkStatus::Disconnected { interface: None }
    );
    assert!(probe.recorded_calls().is_empty());
}

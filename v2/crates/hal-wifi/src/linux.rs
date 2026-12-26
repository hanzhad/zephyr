//! Pure-`std` Linux sysfs implementation of [`WifiStatusPort`].

use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use crate::{parse_operstate, parse_proc_net_wireless, NetworkStatus, WifiProbe, WifiStatusPort};

const DEFAULT_SYSFS_NET_ROOT: &str = "/sys/class/net";
const PROC_NET_WIRELESS: &str = "/proc/net/wireless";
const PREFERRED_INTERFACES: [&str; 2] = ["wlan0", "eth0"];

struct DefaultWifiProbe;

impl WifiProbe for DefaultWifiProbe {
    fn ssid(&self, _iface: &str) -> Option<String> {
        None
    }

    fn signal_dbm(&self, iface: &str) -> Option<i32> {
        let content = fs::read_to_string(PROC_NET_WIRELESS).ok()?;
        parse_proc_net_wireless(&content, iface)
    }
}

/// Read-only Linux sysfs network status reader.
#[derive(Clone)]
pub struct LinuxWifiStatus {
    sysfs_root: PathBuf,
    probe: Arc<dyn WifiProbe>,
}

impl fmt::Debug for LinuxWifiStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinuxWifiStatus")
            .field("sysfs_root", &self.sysfs_root)
            .finish_non_exhaustive()
    }
}

impl LinuxWifiStatus {
    /// Creates a new reader inspecting network interfaces under `sysfs_root`
    /// using the default Linux `/proc/net/wireless` probe.
    pub fn new(sysfs_root: impl Into<PathBuf>) -> Self {
        Self::with_probe(sysfs_root, DefaultWifiProbe)
    }

    /// Creates a new reader inspecting network interfaces under `sysfs_root`
    /// using a custom [`WifiProbe`] for wireless metadata enrichment.
    pub fn with_probe(sysfs_root: impl Into<PathBuf>, probe: impl WifiProbe + 'static) -> Self {
        Self {
            sysfs_root: sysfs_root.into(),
            probe: Arc::new(probe),
        }
    }

    /// Creates a new reader using the standard Linux sysfs path (`/sys/class/net`).
    pub fn default_linux() -> Self {
        Self::new(DEFAULT_SYSFS_NET_ROOT)
    }

    fn is_interface_up(&self, iface: &str) -> bool {
        let operstate_path = self.sysfs_root.join(iface).join("operstate");
        fs::read_to_string(operstate_path)
            .map(|raw| parse_operstate(&raw))
            .unwrap_or(false)
    }

    fn is_wireless(&self, iface: &str) -> bool {
        self.sysfs_root.join(iface).join("wireless").exists()
    }

    fn connected_status(&self, interface: String) -> NetworkStatus {
        let (ssid, signal_dbm) = if self.is_wireless(&interface) {
            (
                self.probe.ssid(&interface),
                self.probe.signal_dbm(&interface),
            )
        } else {
            (None, None)
        };
        NetworkStatus::Connected {
            interface,
            ssid,
            signal_dbm,
        }
    }
}

impl WifiStatusPort for LinuxWifiStatus {
    fn status(&self) -> NetworkStatus {
        for iface in PREFERRED_INTERFACES {
            if self.is_interface_up(iface) {
                return self.connected_status(iface.to_string());
            }
        }

        let Ok(entries) = fs::read_dir(&self.sysfs_root) else {
            return NetworkStatus::Disconnected { interface: None };
        };

        let mut other_ifaces: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name != "lo" && !PREFERRED_INTERFACES.contains(&name.as_str()))
            .collect();
        other_ifaces.sort();

        for iface in other_ifaces {
            if self.is_interface_up(&iface) {
                return self.connected_status(iface);
            }
        }

        NetworkStatus::Disconnected { interface: None }
    }
}

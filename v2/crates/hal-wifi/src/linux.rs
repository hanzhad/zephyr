//! Pure-`std` Linux sysfs implementation of [`WifiStatusPort`].

use std::fs;
use std::path::PathBuf;

use crate::{parse_operstate, NetworkStatus, WifiStatusPort};

const DEFAULT_SYSFS_NET_ROOT: &str = "/sys/class/net";
const PREFERRED_INTERFACES: [&str; 2] = ["wlan0", "eth0"];

/// Read-only Linux sysfs network status reader.
#[derive(Debug, Clone)]
pub struct LinuxWifiStatus {
    sysfs_root: PathBuf,
}

impl LinuxWifiStatus {
    /// Creates a new reader inspecting network interfaces under `sysfs_root`.
    pub fn new(sysfs_root: impl Into<PathBuf>) -> Self {
        Self {
            sysfs_root: sysfs_root.into(),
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

    fn connected_status(interface: String) -> NetworkStatus {
        NetworkStatus::Connected {
            interface,
            ssid: None,
            signal_dbm: None,
        }
    }
}

impl WifiStatusPort for LinuxWifiStatus {
    fn status(&self) -> NetworkStatus {
        for iface in PREFERRED_INTERFACES {
            if self.is_interface_up(iface) {
                return Self::connected_status(iface.to_string());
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
                return Self::connected_status(iface);
            }
        }

        NetworkStatus::Disconnected { interface: None }
    }
}

//! Read-only Wi-Fi and network link status contract for Zephyr v2.
//!
//! Pure `std` with zero external dependencies.

/// Snapshot of a network interface's connection status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkStatus {
    /// Interface is up and connected.
    Connected {
        /// OS interface name (for example `"wlan0"` or `"eth0"`).
        interface: String,
        /// Associated Wi-Fi SSID when known and applicable.
        ssid: Option<String>,
        /// Signal strength in dBm when known and applicable.
        signal_dbm: Option<i32>,
    },
    /// Interface is disconnected or unavailable.
    Disconnected {
        /// OS interface name if a specific interface was inspected.
        interface: Option<String>,
    },
}

/// Parses a Linux sysfs `operstate` value.
///
/// Returns `true` only when the trimmed value equals `"up"` (case-sensitive).
pub fn parse_operstate(raw: &str) -> bool {
    raw.trim() == "up"
}

/// Parses signal level in dBm for `iface` from Linux `/proc/net/wireless` contents.
///
/// Returns `None` when the interface is absent, the content is empty or contains
/// only headers, or the signal level column cannot be parsed as an integer.
pub fn parse_proc_net_wireless(content: &str, iface: &str) -> Option<i32> {
    for line in content.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        if name.trim() != iface {
            continue;
        }
        let level_raw = rest.split_whitespace().nth(2)?;
        let normalized = level_raw.strip_suffix('.').unwrap_or(level_raw);
        return normalized.parse::<i32>().ok();
    }
    None
}

/// Read-only port for querying the current network status snapshot.
pub trait WifiStatusPort: Send + Sync {
    /// Returns the current network status snapshot.
    fn status(&self) -> NetworkStatus;
}

/// Read-only probe for wireless interface metadata (SSID and signal strength).
pub trait WifiProbe: Send + Sync {
    /// Returns the associated Wi-Fi SSID for `iface`, if available.
    fn ssid(&self, iface: &str) -> Option<String>;

    /// Returns the signal strength in dBm for `iface`, if available.
    fn signal_dbm(&self, iface: &str) -> Option<i32>;
}

/// In-memory fake implementation of [`WifiStatusPort`] for tests and callers.
#[derive(Debug, Clone)]
pub struct FakeWifiStatus {
    status: NetworkStatus,
}

impl FakeWifiStatus {
    /// Creates a new fake returning the given initial status snapshot.
    pub fn new(status: NetworkStatus) -> Self {
        Self { status }
    }

    /// Replaces the stored status snapshot returned by subsequent calls.
    pub fn set_status(&mut self, status: NetworkStatus) {
        self.status = status;
    }
}

impl WifiStatusPort for FakeWifiStatus {
    fn status(&self) -> NetworkStatus {
        self.status.clone()
    }
}

mod linux;
pub use linux::LinuxWifiStatus;

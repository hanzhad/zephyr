use std::process::Command;
use std::sync::Mutex;

use tvos_protocol::NetworkKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiBand {
    Band24Ghz,
    Band5Ghz,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkStatus {
    pub device_ip: String,
    pub network_kind: NetworkKind,
    pub wifi_band: WifiBand,
    pub hotspot_active: bool,
}

pub fn build_ip_addr_cmd(iface: &str) -> Vec<String> {
    vec![
        "ip".to_owned(),
        "-4".to_owned(),
        "-o".to_owned(),
        "addr".to_owned(),
        "show".to_owned(),
        "dev".to_owned(),
        iface.to_owned(),
    ]
}

pub fn build_iw_link_cmd(iface: &str) -> Vec<String> {
    vec![
        "iw".to_owned(),
        "dev".to_owned(),
        iface.to_owned(),
        "link".to_owned(),
    ]
}

pub fn parse_ipv4_from_ip_output(output: &str) -> Option<String> {
    for token in output.split_whitespace() {
        if let Some((ip, _cidr)) = token.split_once('/')
            && ip.split('.').count() == 4
            && ip.split('.').all(|oct| oct.parse::<u8>().is_ok())
        {
            return Some(ip.to_owned());
        }
    }
    None
}

pub fn parse_wifi_band_from_iw_output(output: &str) -> WifiBand {
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("freq:")
            && let Ok(freq_mhz) = rest.trim().split('.').next().unwrap_or("").parse::<u32>()
        {
            if (2400..2500).contains(&freq_mhz) {
                return WifiBand::Band24Ghz;
            }
            if (4900..=5900).contains(&freq_mhz) {
                return WifiBand::Band5Ghz;
            }
        }
    }
    WifiBand::None
}

pub trait NetworkController: Send + Sync {
    fn device_ip(&self) -> String;
    fn network_kind(&self) -> NetworkKind;
    fn wifi_band(&self) -> WifiBand;
    fn hotspot_active(&self) -> bool;
    fn status(&self) -> NetworkStatus {
        NetworkStatus {
            device_ip: self.device_ip(),
            network_kind: self.network_kind(),
            wifi_band: self.wifi_band(),
            hotspot_active: self.hotspot_active(),
        }
    }
}

/// Real Linux `ip` / `iw` network status inspector.
#[derive(Debug)]
pub struct SystemNetworkController {
    wifi_iface: String,
    eth_iface: String,
}

impl SystemNetworkController {
    pub fn new(wifi_iface: impl Into<String>, eth_iface: impl Into<String>) -> Self {
        Self {
            wifi_iface: wifi_iface.into(),
            eth_iface: eth_iface.into(),
        }
    }

    fn query_iface_ip(&self, iface: &str) -> Option<String> {
        let cmd = build_ip_addr_cmd(iface);
        let (prog, args) = cmd.split_first()?;
        let out = Command::new(prog).args(args).output().ok()?;
        if !out.status.success() {
            return None;
        }
        parse_ipv4_from_ip_output(&String::from_utf8_lossy(&out.stdout))
    }
}

impl Default for SystemNetworkController {
    fn default() -> Self {
        Self::new("wlan0", "eth0")
    }
}

impl NetworkController for SystemNetworkController {
    fn device_ip(&self) -> String {
        self.query_iface_ip(&self.eth_iface)
            .or_else(|| self.query_iface_ip(&self.wifi_iface))
            .unwrap_or_else(|| "127.0.0.1".to_owned())
    }

    fn network_kind(&self) -> NetworkKind {
        if self.query_iface_ip(&self.eth_iface).is_some() {
            NetworkKind::Ethernet
        } else {
            NetworkKind::Wifi
        }
    }

    fn wifi_band(&self) -> WifiBand {
        let cmd = build_iw_link_cmd(&self.wifi_iface);
        let Some((prog, args)) = cmd.split_first() else {
            return WifiBand::None;
        };
        let Ok(out) = Command::new(prog).args(args).output() else {
            return WifiBand::None;
        };
        if !out.status.success() {
            return WifiBand::None;
        }
        parse_wifi_band_from_iw_output(&String::from_utf8_lossy(&out.stdout))
    }

    fn hotspot_active(&self) -> bool {
        false
    }
}

/// Deterministic headless network mock for WSL2 tests.
#[derive(Debug)]
pub struct MockNetworkController {
    state: Mutex<NetworkStatus>,
}

impl MockNetworkController {
    pub fn new(status: NetworkStatus) -> Self {
        Self {
            state: Mutex::new(status),
        }
    }

    pub fn set_wifi_band(&self, band: WifiBand) {
        if let Ok(mut g) = self.state.lock() {
            g.wifi_band = band;
        }
    }

    pub fn set_hotspot_active(&self, active: bool) {
        if let Ok(mut g) = self.state.lock() {
            g.hotspot_active = active;
        }
    }
}

impl Default for MockNetworkController {
    fn default() -> Self {
        Self::new(NetworkStatus {
            device_ip: "192.168.1.42".to_owned(),
            network_kind: NetworkKind::Wifi,
            wifi_band: WifiBand::Band5Ghz,
            hotspot_active: false,
        })
    }
}

impl NetworkController for MockNetworkController {
    fn device_ip(&self) -> String {
        self.state
            .lock()
            .map(|g| g.device_ip.clone())
            .unwrap_or_default()
    }

    fn network_kind(&self) -> NetworkKind {
        self.state
            .lock()
            .map(|g| g.network_kind)
            .unwrap_or(NetworkKind::Wifi)
    }

    fn wifi_band(&self) -> WifiBand {
        self.state.lock().map(|g| g.wifi_band).unwrap_or(WifiBand::None)
    }

    fn hotspot_active(&self) -> bool {
        self.state.lock().map(|g| g.hotspot_active).unwrap_or(false)
    }
}

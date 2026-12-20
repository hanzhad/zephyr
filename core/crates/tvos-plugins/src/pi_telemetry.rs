use serde::{Deserialize, Serialize};

use crate::error::PluginError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdNotifyState { Ready, Stopping, Watchdog, Status(String) }

impl SdNotifyState {
    pub fn format_payload(&self) -> String {
        match self {
            Self::Ready => "READY=1".into(),
            Self::Stopping => "STOPPING=1".into(),
            Self::Watchdog => "WATCHDOG=1".into(),
            Self::Status(msg) => format!("STATUS={}", msg.replace(['\r', '\n'], " ")),
        }
    }
}

pub fn send_sd_notify(socket_path: Option<&str>, state: &SdNotifyState) -> Result<bool, PluginError> {
    let Some(path) = socket_path.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(false); };
    #[cfg(unix)]
    {
        let sock = std::os::unix::net::UnixDatagram::unbound().map_err(|e| PluginError::HostFetchFailed(e.to_string()))?;
        sock.send_to(state.format_payload().as_bytes(), path).map_err(|e| PluginError::HostFetchFailed(e.to_string()))?;
        Ok(true)
    }
    #[cfg(not(unix))]
    { let _ = (path, state); Ok(false) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VcgencmdThrottleFlags {
    pub raw_mask: u32,
    pub under_voltage_now: bool,
    pub freq_capped_now: bool,
    pub throttled_now: bool,
    pub under_voltage_occurred: bool,
    pub freq_capped_occurred: bool,
    pub throttled_occurred: bool,
}

impl VcgencmdThrottleFlags {
    pub const fn from_mask(m: u32) -> Self {
        Self {
            raw_mask: m,
            under_voltage_now: (m & 1) != 0,
            freq_capped_now: (m & 2) != 0,
            throttled_now: (m & 4) != 0,
            under_voltage_occurred: (m & (1 << 16)) != 0,
            freq_capped_occurred: (m & (1 << 17)) != 0,
            throttled_occurred: (m & (1 << 18)) != 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiHardwareDiagnostics {
    pub temp_celsius: f32,
    pub throttled: VcgencmdThrottleFlags,
    pub arm_freq_hz: Option<u64>,
}

pub fn parse_vcgencmd_temp(raw: &str) -> Result<f32, PluginError> {
    raw.trim().strip_prefix("temp=").and_then(|v| v.strip_suffix("'C"))
        .ok_or_else(|| PluginError::ProbeFailed("invalid temp".into()))?
        .parse().map_err(|e: std::num::ParseFloatError| PluginError::ProbeFailed(e.to_string()))
}

pub fn parse_vcgencmd_throttled(raw: &str) -> Result<VcgencmdThrottleFlags, PluginError> {
    let s = raw.trim();
    let hex = s.strip_prefix("throttled=0x").or_else(|| s.strip_prefix("throttled=0X"))
        .ok_or_else(|| PluginError::ProbeFailed("invalid throttled".into()))?;
    u32::from_str_radix(hex, 16).map(VcgencmdThrottleFlags::from_mask)
        .map_err(|e| PluginError::ProbeFailed(e.to_string()))
}

pub fn parse_vcgencmd_clock(raw: &str) -> Result<u64, PluginError> {
    raw.trim().split_once('=').ok_or_else(|| PluginError::ProbeFailed("invalid clock".into()))?.1
        .parse().map_err(|e: std::num::ParseIntError| PluginError::ProbeFailed(e.to_string()))
}

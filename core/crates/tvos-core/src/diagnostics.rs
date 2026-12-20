//! Raspberry Pi 3B+ hardware health diagnostics and systemd `sd_notify` client.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Environment variable set by systemd for `Type=notify` and watchdog sockets.
pub const NOTIFY_SOCKET_ENV: &str = "NOTIFY_SOCKET";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DiagnosticsError {
    #[error("failed to parse diagnostics output: {0}")]
    Parse(String),
    #[error("hardware probe command failed: {0}")]
    ProbeCommand(String),
    #[error("diagnostics I/O error: {0}")]
    Io(String),
    #[error("invalid NOTIFY_SOCKET address: {0}")]
    InvalidNotifySocket(String),
}

/// Decoded Raspberry Pi VideoCore `vcgencmd get_throttled` bitmask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ThrottleFlags {
    pub raw: u32,
    pub under_voltage_now: bool,
    pub arm_freq_capped_now: bool,
    pub throttled_now: bool,
    pub soft_temp_limit_now: bool,
    pub under_voltage_occurred: bool,
    pub arm_freq_capped_occurred: bool,
    pub throttled_occurred: bool,
    pub soft_temp_limit_occurred: bool,
}

impl ThrottleFlags {
    pub const fn from_raw(raw: u32) -> Self {
        Self {
            raw,
            under_voltage_now: (raw & (1 << 0)) != 0,
            arm_freq_capped_now: (raw & (1 << 1)) != 0,
            throttled_now: (raw & (1 << 2)) != 0,
            soft_temp_limit_now: (raw & (1 << 3)) != 0,
            under_voltage_occurred: (raw & (1 << 16)) != 0,
            arm_freq_capped_occurred: (raw & (1 << 17)) != 0,
            throttled_occurred: (raw & (1 << 18)) != 0,
            soft_temp_limit_occurred: (raw & (1 << 19)) != 0,
        }
    }

    pub const fn any_active(&self) -> bool {
        self.under_voltage_now
            || self.arm_freq_capped_now
            || self.throttled_now
            || self.soft_temp_limit_now
    }

    pub const fn any_occurred(&self) -> bool {
        self.under_voltage_occurred
            || self.arm_freq_capped_occurred
            || self.throttled_occurred
            || self.soft_temp_limit_occurred
    }
}

/// Parsed memory and zram/swap counters from `/proc/meminfo` (in KiB).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MemInfo {
    pub mem_total_kib: u64,
    pub mem_available_kib: u64,
    pub swap_total_kib: u64,
    pub swap_free_kib: u64,
}

impl MemInfo {
    pub const fn swap_used_kib(&self) -> u64 {
        self.swap_total_kib.saturating_sub(self.swap_free_kib)
    }

    pub fn mem_available_pct(&self) -> f32 {
        if self.mem_total_kib == 0 {
            return 0.0;
        }
        (self.mem_available_kib as f64 / self.mem_total_kib as f64 * 100.0) as f32
    }

    pub fn swap_used_pct(&self) -> f32 {
        if self.swap_total_kib == 0 {
            return 0.0;
        }
        (self.swap_used_kib() as f64 / self.swap_total_kib as f64 * 100.0) as f32
    }
}

/// Warning thresholds tuned for Raspberry Pi 3B+ (1 GiB RAM + zram swap).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HealthThresholds {
    pub temp_warn_c: f32,
    pub temp_critical_c: f32,
    pub min_available_mem_pct: f32,
    pub max_swap_used_pct: f32,
}

impl Default for HealthThresholds {
    fn default() -> Self {
        Self {
            temp_warn_c: 70.0,
            temp_critical_c: 80.0,
            min_available_mem_pct: 15.0,
            max_swap_used_pct: 75.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HealthWarning {
    HighTemperature,
    CriticalTemperature,
    UnderVoltageActive,
    UnderVoltageHistorical,
    FrequencyCappedActive,
    FrequencyCappedHistorical,
    ThrottledActive,
    ThrottledHistorical,
    SoftTempLimitActive,
    SoftTempLimitHistorical,
    LowAvailableMemory,
    HighSwapPressure,
    TempProbeUnavailable,
    ThrottleProbeUnavailable,
    MemInfoProbeUnavailable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceHealthReport {
    pub temp_celsius: Option<f32>,
    pub throttle: Option<ThrottleFlags>,
    pub memory: Option<MemInfo>,
    pub warnings: Vec<HealthWarning>,
}

impl DeviceHealthReport {
    pub fn is_healthy(&self) -> bool {
        self.warnings.is_empty()
    }

    pub fn has_warning(&self, warning: &HealthWarning) -> bool {
        self.warnings.iter().any(|w| w == warning)
    }
}

/// Abstraction over hardware probes so diagnostics can be tested without a Raspberry Pi.
pub trait HardwareProbe: Send + Sync {
    fn read_measure_temp(&self) -> Result<String, DiagnosticsError>;
    fn read_get_throttled(&self) -> Result<String, DiagnosticsError>;
    fn read_meminfo(&self) -> Result<String, DiagnosticsError>;
}

/// Production Linux probe reading `vcgencmd` and `/proc/meminfo`.
#[derive(Debug, Clone)]
pub struct LinuxHardwareProbe {
    vcgencmd_path: PathBuf,
    meminfo_path: PathBuf,
}

impl LinuxHardwareProbe {
    pub fn new() -> Self {
        Self {
            vcgencmd_path: PathBuf::from("vcgencmd"),
            meminfo_path: PathBuf::from("/proc/meminfo"),
        }
    }

    pub fn with_paths(
        vcgencmd_path: impl Into<PathBuf>,
        meminfo_path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            vcgencmd_path: vcgencmd_path.into(),
            meminfo_path: meminfo_path.into(),
        }
    }

    fn run_vcgencmd(&self, arg: &str) -> Result<String, DiagnosticsError> {
        let output = Command::new(&self.vcgencmd_path)
            .arg(arg)
            .output()
            .map_err(|e| DiagnosticsError::ProbeCommand(format!("vcgencmd {arg}: {e}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(DiagnosticsError::ProbeCommand(format!(
                "vcgencmd {arg} exited with {}: {}",
                output.status,
                stderr.trim()
            )));
        }
        String::from_utf8(output.stdout)
            .map_err(|e| DiagnosticsError::Parse(format!("vcgencmd {arg} utf8: {e}")))
    }
}

impl Default for LinuxHardwareProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl HardwareProbe for LinuxHardwareProbe {
    fn read_measure_temp(&self) -> Result<String, DiagnosticsError> {
        self.run_vcgencmd("measure_temp")
    }

    fn read_get_throttled(&self) -> Result<String, DiagnosticsError> {
        self.run_vcgencmd("get_throttled")
    }

    fn read_meminfo(&self) -> Result<String, DiagnosticsError> {
        fs::read_to_string(&self.meminfo_path)
            .map_err(|e| DiagnosticsError::Io(format!("{}: {e}", self.meminfo_path.display())))
    }
}

/// Deterministic in-memory probe for unit and integration tests.
#[derive(Debug, Clone)]
pub struct FakeHardwareProbe {
    pub measure_temp: Result<String, DiagnosticsError>,
    pub get_throttled: Result<String, DiagnosticsError>,
    pub meminfo: Result<String, DiagnosticsError>,
}

impl FakeHardwareProbe {
    pub fn from_outputs(temp: &str, throttled: &str, meminfo: &str) -> Self {
        Self {
            measure_temp: Ok(temp.to_owned()),
            get_throttled: Ok(throttled.to_owned()),
            meminfo: Ok(meminfo.to_owned()),
        }
    }
}

impl HardwareProbe for FakeHardwareProbe {
    fn read_measure_temp(&self) -> Result<String, DiagnosticsError> {
        self.measure_temp.clone()
    }

    fn read_get_throttled(&self) -> Result<String, DiagnosticsError> {
        self.get_throttled.clone()
    }

    fn read_meminfo(&self) -> Result<String, DiagnosticsError> {
        self.meminfo.clone()
    }
}

/// Parse `vcgencmd measure_temp` output such as `temp=48.7'C`.
pub fn parse_measure_temp(raw: &str) -> Result<f32, DiagnosticsError> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("temp=")
        .ok_or_else(|| DiagnosticsError::Parse(format!("missing 'temp=' prefix: '{trimmed}'")))?;
    let numeric = rest
        .strip_suffix("'C")
        .or_else(|| rest.strip_suffix('C'))
        .unwrap_or(rest)
        .trim();
    numeric
        .parse::<f32>()
        .map_err(|e| DiagnosticsError::Parse(format!("invalid temperature '{numeric}': {e}")))
}

/// Parse `vcgencmd get_throttled` output such as `throttled=0x50005`.
pub fn parse_get_throttled(raw: &str) -> Result<ThrottleFlags, DiagnosticsError> {
    let trimmed = raw.trim();
    let rest = trimmed.strip_prefix("throttled=").ok_or_else(|| {
        DiagnosticsError::Parse(format!("missing 'throttled=' prefix: '{trimmed}'"))
    })?;
    let hex = rest
        .strip_prefix("0x")
        .or_else(|| rest.strip_prefix("0X"))
        .unwrap_or(rest);
    let bits = u32::from_str_radix(hex, 16)
        .map_err(|e| DiagnosticsError::Parse(format!("invalid throttle hex '{rest}': {e}")))?;
    Ok(ThrottleFlags::from_raw(bits))
}

/// Parse `/proc/meminfo` for total/available memory and swap/zram usage.
pub fn parse_meminfo(raw: &str) -> Result<MemInfo, DiagnosticsError> {
    let mut mem_total = None;
    let mut mem_available = None;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;

    for line in raw.lines() {
        let Some((key, value_part)) = line.split_once(':') else {
            continue;
        };
        let Some(num_str) = value_part.split_whitespace().next() else {
            continue;
        };
        let Ok(value_kib) = num_str.parse::<u64>() else {
            continue;
        };
        match key.trim() {
            "MemTotal" => mem_total = Some(value_kib),
            "MemAvailable" => mem_available = Some(value_kib),
            "SwapTotal" => swap_total = value_kib,
            "SwapFree" => swap_free = value_kib,
            _ => {}
        }
    }

    let mem_total_kib = mem_total
        .ok_or_else(|| DiagnosticsError::Parse("missing MemTotal in /proc/meminfo".into()))?;
    let mem_available_kib = mem_available
        .ok_or_else(|| DiagnosticsError::Parse("missing MemAvailable in /proc/meminfo".into()))?;

    Ok(MemInfo {
        mem_total_kib,
        mem_available_kib,
        swap_total_kib: swap_total,
        swap_free_kib: swap_free,
    })
}

/// Collect a complete `DeviceHealthReport`, tolerating individual probe failures.
pub fn collect_health_report(
    probe: &dyn HardwareProbe,
    thresholds: &HealthThresholds,
) -> DeviceHealthReport {
    let mut warnings = Vec::new();

    let temp_celsius = match probe.read_measure_temp().and_then(|s| parse_measure_temp(&s)) {
        Ok(temp) => {
            if temp >= thresholds.temp_critical_c {
                warnings.push(HealthWarning::CriticalTemperature);
            } else if temp >= thresholds.temp_warn_c {
                warnings.push(HealthWarning::HighTemperature);
            }
            Some(temp)
        }
        Err(_) => {
            warnings.push(HealthWarning::TempProbeUnavailable);
            None
        }
    };

    let throttle = match probe
        .read_get_throttled()
        .and_then(|s| parse_get_throttled(&s))
    {
        Ok(flags) => {
            push_throttle_warnings(flags, &mut warnings);
            Some(flags)
        }
        Err(_) => {
            warnings.push(HealthWarning::ThrottleProbeUnavailable);
            None
        }
    };

    let memory = match probe.read_meminfo().and_then(|s| parse_meminfo(&s)) {
        Ok(mem) => {
            if mem.mem_available_pct() < thresholds.min_available_mem_pct {
                warnings.push(HealthWarning::LowAvailableMemory);
            }
            if mem.swap_total_kib > 0 && mem.swap_used_pct() >= thresholds.max_swap_used_pct {
                warnings.push(HealthWarning::HighSwapPressure);
            }
            Some(mem)
        }
        Err(_) => {
            warnings.push(HealthWarning::MemInfoProbeUnavailable);
            None
        }
    };

    DeviceHealthReport {
        temp_celsius,
        throttle,
        memory,
        warnings,
    }
}

fn push_throttle_warnings(flags: ThrottleFlags, warnings: &mut Vec<HealthWarning>) {
    if flags.under_voltage_now {
        warnings.push(HealthWarning::UnderVoltageActive);
    }
    if flags.under_voltage_occurred {
        warnings.push(HealthWarning::UnderVoltageHistorical);
    }
    if flags.arm_freq_capped_now {
        warnings.push(HealthWarning::FrequencyCappedActive);
    }
    if flags.arm_freq_capped_occurred {
        warnings.push(HealthWarning::FrequencyCappedHistorical);
    }
    if flags.throttled_now {
        warnings.push(HealthWarning::ThrottledActive);
    }
    if flags.throttled_occurred {
        warnings.push(HealthWarning::ThrottledHistorical);
    }
    if flags.soft_temp_limit_now {
        warnings.push(HealthWarning::SoftTempLimitActive);
    }
    if flags.soft_temp_limit_occurred {
        warnings.push(HealthWarning::SoftTempLimitHistorical);
    }
}

/// Zero-dependency systemd `sd_notify` Unix datagram client.
#[derive(Debug, Clone, Default)]
pub struct SdNotifier {
    socket: Option<String>,
}

impl SdNotifier {
    pub fn from_env() -> Self {
        let socket = std::env::var(NOTIFY_SOCKET_ENV)
            .ok()
            .filter(|s| !s.is_empty());
        Self { socket }
    }

    pub fn from_socket(socket: Option<String>) -> Self {
        Self {
            socket: socket.filter(|s| !s.is_empty()),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.socket.is_some()
    }

    pub fn notify_ready(&self) -> Result<bool, DiagnosticsError> {
        self.notify("READY=1")
    }

    pub fn notify_watchdog(&self) -> Result<bool, DiagnosticsError> {
        self.notify("WATCHDOG=1")
    }

    pub fn notify_status(&self, status: &str) -> Result<bool, DiagnosticsError> {
        let sanitized: String = status
            .chars()
            .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
            .collect();
        self.notify(&format!("STATUS={sanitized}"))
    }

    pub fn notify_stopping(&self) -> Result<bool, DiagnosticsError> {
        self.notify("STOPPING=1")
    }

    pub fn notify(&self, state: &str) -> Result<bool, DiagnosticsError> {
        let Some(addr) = self.socket.as_deref() else {
            return Ok(false);
        };
        send_sd_notify_datagram(addr, state)?;
        Ok(true)
    }
}

/// Send a raw `sd_notify` state payload using `NOTIFY_SOCKET` from the environment.
pub fn sd_notify(state: &str) -> Result<bool, DiagnosticsError> {
    SdNotifier::from_env().notify(state)
}

/// Collect a hardware health report and emit `STATUS=...` + `WATCHDOG=1` via `sd_notify`.
pub fn publish_health_watchdog(notifier: &SdNotifier, probe: &dyn HardwareProbe, thresholds: &HealthThresholds) -> DeviceHealthReport {
    let report = collect_health_report(probe, thresholds);
    let temp = report.temp_celsius.map_or_else(|| "n/a".into(), |t| format!("{t:.1}C"));
    let mem = report.memory.map_or_else(|| "n/a".into(), |m| format!("{:.0}%", m.mem_available_pct()));
    let status = format!("temp={temp} mem_avail={mem} warnings={}", report.warnings.len());
    if !report.is_healthy() {
        tracing::warn!(warnings = ?report.warnings, %status, "hardware health warnings");
    }
    if let Err(err) = notifier.notify_status(&status) {
        tracing::warn!(error = %err, "sd_notify STATUS failed");
    }
    if let Err(err) = notifier.notify_watchdog() {
        tracing::warn!(error = %err, "sd_notify WATCHDOG=1 failed");
    }
    report
}

#[cfg(unix)]
fn send_sd_notify_datagram(addr: &str, state: &str) -> Result<(), DiagnosticsError> {
    use std::os::unix::net::UnixDatagram;

    if let Some(abstract_name) = addr.strip_prefix('@') {
        if abstract_name.is_empty() {
            return Err(DiagnosticsError::InvalidNotifySocket(
                "abstract socket name cannot be empty".into(),
            ));
        }
        return send_abstract_datagram(abstract_name, state.as_bytes());
    }

    if !addr.starts_with('/') {
        return Err(DiagnosticsError::InvalidNotifySocket(format!(
            "NOTIFY_SOCKET must start with '/' or '@': '{addr}'"
        )));
    }

    let socket = UnixDatagram::unbound()
        .map_err(|e| DiagnosticsError::Io(format!("UnixDatagram::unbound: {e}")))?;
    socket
        .send_to(state.as_bytes(), addr)
        .map_err(|e| DiagnosticsError::Io(format!("sd_notify send_to '{addr}': {e}")))?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn send_abstract_datagram(name: &str, payload: &[u8]) -> Result<(), DiagnosticsError> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixDatagram};

    let sock_addr = SocketAddr::from_abstract_name(name.as_bytes()).map_err(|e| {
        DiagnosticsError::InvalidNotifySocket(format!("abstract socket '@{name}': {e}"))
    })?;
    let socket = UnixDatagram::unbound()
        .map_err(|e| DiagnosticsError::Io(format!("UnixDatagram::unbound: {e}")))?;
    socket
        .connect_addr(&sock_addr)
        .map_err(|e| DiagnosticsError::Io(format!("sd_notify connect '@{name}': {e}")))?;
    socket
        .send(payload)
        .map_err(|e| DiagnosticsError::Io(format!("sd_notify send '@{name}': {e}")))?;
    Ok(())
}

#[cfg(all(unix, not(target_os = "linux")))]
fn send_abstract_datagram(name: &str, _payload: &[u8]) -> Result<(), DiagnosticsError> {
    Err(DiagnosticsError::InvalidNotifySocket(format!(
        "abstract Unix sockets ('@{name}') are only supported on Linux"
    )))
}

#[cfg(not(unix))]
fn send_sd_notify_datagram(_addr: &str, _state: &str) -> Result<(), DiagnosticsError> {
    Ok(())
}

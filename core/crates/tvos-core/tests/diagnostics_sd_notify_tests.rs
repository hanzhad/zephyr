use std::os::unix::net::UnixDatagram;
use std::time::Duration;

use tvos_core::diagnostics::{
    DeviceHealthReport, DiagnosticsError, FakeHardwareProbe, HealthThresholds, HealthWarning,
    SdNotifier, ThrottleFlags, collect_health_report, parse_get_throttled, parse_measure_temp,
    parse_meminfo, publish_health_watchdog,
};

#[test]
fn parse_measure_temp_valid_and_invalid_inputs() {
    assert_eq!(parse_measure_temp("temp=48.7'C\n").unwrap(), 48.7);
    assert_eq!(parse_measure_temp("  temp=60'C  ").unwrap(), 60.0);
    assert_eq!(parse_measure_temp("temp=82.5'C").unwrap(), 82.5);

    assert!(parse_measure_temp("").is_err());
    assert!(parse_measure_temp("temp=notanumber'C").is_err());
    assert!(parse_measure_temp("volt=1.2000V").is_err());
}

#[test]
fn parse_get_throttled_decodes_active_and_historical_bits() {
    let clean = parse_get_throttled("throttled=0x0\n").unwrap();
    assert_eq!(clean.raw, 0);
    assert!(!clean.any_active());
    assert!(!clean.any_occurred());

    let combined = parse_get_throttled("throttled=0x50005\n").unwrap();
    assert_eq!(combined.raw, 0x50005);
    assert!(combined.under_voltage_now);
    assert!(!combined.arm_freq_capped_now);
    assert!(combined.throttled_now);
    assert!(!combined.soft_temp_limit_now);
    assert!(combined.under_voltage_occurred);
    assert!(!combined.arm_freq_capped_occurred);
    assert!(combined.throttled_occurred);
    assert!(!combined.soft_temp_limit_occurred);
    assert!(combined.any_active());
    assert!(combined.any_occurred());

    let all_bits = parse_get_throttled("  throttled=0XF000F  ").unwrap();
    assert_eq!(
        all_bits,
        ThrottleFlags {
            raw: 0xF000F,
            under_voltage_now: true,
            arm_freq_capped_now: true,
            throttled_now: true,
            soft_temp_limit_now: true,
            under_voltage_occurred: true,
            arm_freq_capped_occurred: true,
            throttled_occurred: true,
            soft_temp_limit_occurred: true,
        }
    );

    assert!(parse_get_throttled("").is_err());
    assert!(parse_get_throttled("throttled=0xZZZ").is_err());
    assert!(parse_get_throttled("other=0x0").is_err());
}

#[test]
fn parse_meminfo_extracts_memory_and_zram_swap_metrics() {
    let sample = "\
MemTotal:         945000 kB
MemFree:          120000 kB
MemAvailable:     472500 kB
Buffers:           30000 kB
Cached:           310000 kB
SwapTotal:        524288 kB
SwapFree:         131072 kB
";
    let mem = parse_meminfo(sample).unwrap();
    assert_eq!(mem.mem_total_kib, 945_000);
    assert_eq!(mem.mem_available_kib, 472_500);
    assert_eq!(mem.swap_total_kib, 524_288);
    assert_eq!(mem.swap_free_kib, 131_072);
    assert_eq!(mem.swap_used_kib(), 393_216);
    assert!((mem.mem_available_pct() - 50.0).abs() < 0.01);
    assert!((mem.swap_used_pct() - 75.0).abs() < 0.01);

    let no_swap = "MemTotal: 1000000 kB\nMemAvailable: 500000 kB\n";
    let mem_no_swap = parse_meminfo(no_swap).unwrap();
    assert_eq!(mem_no_swap.swap_total_kib, 0);
    assert_eq!(mem_no_swap.swap_used_kib(), 0);
    assert_eq!(mem_no_swap.swap_used_pct(), 0.0);

    assert!(parse_meminfo("MemFree: 1000 kB\n").is_err());
}

#[test]
fn collect_health_report_healthy_and_warning_states() {
    let healthy_probe = FakeHardwareProbe::from_outputs(
        "temp=51.2'C\n",
        "throttled=0x0\n",
        "MemTotal: 945000 kB\nMemAvailable: 500000 kB\nSwapTotal: 524288 kB\nSwapFree: 400000 kB\n",
    );
    let report = collect_health_report(&healthy_probe, &HealthThresholds::default());
    assert!(report.is_healthy());
    assert_eq!(report.temp_celsius, Some(51.2));
    assert!(report.warnings.is_empty());

    let serialized = serde_json::to_string(&report).unwrap();
    let roundtrip: DeviceHealthReport = serde_json::from_str(&serialized).unwrap();
    assert_eq!(roundtrip, report);

    let stressed_probe = FakeHardwareProbe::from_outputs(
        "temp=83.4'C\n",
        "throttled=0x50005\n",
        "MemTotal: 1000000 kB\nMemAvailable: 100000 kB\nSwapTotal: 500000 kB\nSwapFree: 50000 kB\n",
    );
    let stressed = collect_health_report(&stressed_probe, &HealthThresholds::default());
    assert!(!stressed.is_healthy());
    assert!(stressed.has_warning(&HealthWarning::CriticalTemperature));
    assert!(stressed.has_warning(&HealthWarning::UnderVoltageActive));
    assert!(stressed.has_warning(&HealthWarning::UnderVoltageHistorical));
    assert!(stressed.has_warning(&HealthWarning::ThrottledActive));
    assert!(stressed.has_warning(&HealthWarning::ThrottledHistorical));
    assert!(stressed.has_warning(&HealthWarning::LowAvailableMemory));
    assert!(stressed.has_warning(&HealthWarning::HighSwapPressure));
}

#[test]
fn collect_health_report_survives_partial_probe_failures() {
    let partial_probe = FakeHardwareProbe {
        measure_temp: Err(DiagnosticsError::ProbeCommand("vcgencmd not found".into())),
        get_throttled: Err(DiagnosticsError::ProbeCommand("vcgencmd not found".into())),
        meminfo: Ok("MemTotal: 945000 kB\nMemAvailable: 400000 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n".into()),
    };

    let report = collect_health_report(&partial_probe, &HealthThresholds::default());
    assert!(report.temp_celsius.is_none());
    assert!(report.throttle.is_none());
    assert!(report.memory.is_some());
    assert!(report.has_warning(&HealthWarning::TempProbeUnavailable));
    assert!(report.has_warning(&HealthWarning::ThrottleProbeUnavailable));
    assert!(!report.has_warning(&HealthWarning::MemInfoProbeUnavailable));
}

#[test]
fn sd_notify_noop_when_unset_and_rejects_invalid_addresses() {
    let unset = SdNotifier::from_socket(None);
    assert!(!unset.is_enabled());
    assert!(!unset.notify_ready().unwrap());
    assert!(!unset.notify_watchdog().unwrap());
    assert!(!unset.notify_stopping().unwrap());

    let empty = SdNotifier::from_socket(Some(String::new()));
    assert!(!empty.is_enabled());
    assert!(!empty.notify_ready().unwrap());

    let invalid_relative = SdNotifier::from_socket(Some("relative/notify.sock".into()));
    assert!(invalid_relative.notify_ready().is_err());

    let empty_abstract = SdNotifier::from_socket(Some("@".into()));
    assert!(empty_abstract.notify_ready().is_err());
}

#[test]
fn sd_notify_delivers_datagrams_over_filesystem_unix_socket() {
    let dir = std::env::temp_dir().join(format!(
        "zephyr-sd-notify-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sock_path = dir.join("notify.sock");

    let receiver = UnixDatagram::bind(&sock_path).unwrap();
    receiver
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();

    let notifier = SdNotifier::from_socket(Some(sock_path.to_string_lossy().into_owned()));
    assert!(notifier.is_enabled());

    assert!(notifier.notify_ready().unwrap());
    assert!(notifier.notify_watchdog().unwrap());
    assert!(notifier.notify_status("ok\nREADY=0").unwrap());
    assert!(notifier.notify_stopping().unwrap());

    let mut buf = [0u8; 256];
    let n1 = receiver.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n1], b"READY=1");

    let n2 = receiver.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n2], b"WATCHDOG=1");

    let n3 = receiver.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n3], b"STATUS=ok READY=0");

    let n4 = receiver.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n4], b"STOPPING=1");

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_os = "linux")]
#[test]
fn sd_notify_delivers_datagrams_over_abstract_unix_socket() {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::SocketAddr;

    let abstract_name = format!("zephyr-sd-notify-abstract-{}", std::process::id());
    let bind_addr = SocketAddr::from_abstract_name(abstract_name.as_bytes()).unwrap();
    let receiver = UnixDatagram::bind_addr(&bind_addr).unwrap();
    receiver
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();

    let notifier = SdNotifier::from_socket(Some(format!("@{abstract_name}")));
    assert!(notifier.is_enabled());

    assert!(notifier.notify_ready().unwrap());
    assert!(notifier.notify_watchdog().unwrap());

    let mut buf = [0u8; 128];
    let n1 = receiver.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n1], b"READY=1");

    let n2 = receiver.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n2], b"WATCHDOG=1");
}

#[test]
fn publish_health_watchdog_emits_status_and_watchdog_over_unix_socket() {
    let dir = std::env::temp_dir().join(format!(
        "zephyr-sd-watchdog-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sock_path = dir.join("watchdog.sock");

    let receiver = UnixDatagram::bind(&sock_path).unwrap();
    receiver
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();

    let notifier = SdNotifier::from_socket(Some(sock_path.to_string_lossy().into_owned()));
    let probe = FakeHardwareProbe::from_outputs(
        "temp=51.2'C\n",
        "throttled=0x0\n",
        "MemTotal: 1000000 kB\nMemAvailable: 500000 kB\nSwapTotal: 524288 kB\nSwapFree: 400000 kB\n",
    );

    let report = publish_health_watchdog(&notifier, &probe, &HealthThresholds::default());
    assert!(report.is_healthy());
    assert_eq!(report.temp_celsius, Some(51.2));

    let mut buf = [0u8; 256];
    let n1 = receiver.recv(&mut buf).unwrap();
    let status = std::str::from_utf8(&buf[..n1]).unwrap();
    assert!(status.starts_with("STATUS="), "unexpected status: {status}");
    assert!(status.contains("temp=51.2C"), "missing temp in {status}");
    assert!(status.contains("mem_avail=50%"), "missing mem_avail in {status}");
    assert!(status.contains("warnings=0"), "missing warnings in {status}");

    let n2 = receiver.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n2], b"WATCHDOG=1");

    let _ = std::fs::remove_dir_all(&dir);
}

//! Acceptance tests for `kernel-health` typed subsystem health probes.
//!
//! Expected public contract (pure, offline, zero I/O, zero panics):
//! - `HealthStatus`: `enum { Healthy, Degraded, Unhealthy }` deriving
//!   `Debug, Clone, Copy, PartialEq, Eq`
//! - `SubsystemCheck`: struct with public fields `name: String`,
//!   `status: HealthStatus`, `detail: String`, and constructor
//!   `SubsystemCheck::new(name: impl Into<String>, status: HealthStatus, detail: impl Into<String>) -> Self`
//! - `HealthReport`: struct with public fields `overall: HealthStatus` and
//!   `checks: Vec<SubsystemCheck>`, plus `HealthReport::from_checks(checks: Vec<SubsystemCheck>) -> Self`
//! - `HealthMonitor`: struct with `Default`, `HealthMonitor::new() -> Self`,
//!   `register<F>(&mut self, probe: F) where F: Fn() -> SubsystemCheck + Send + Sync + 'static`,
//!   and `evaluate(&self) -> HealthReport`

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use kernel_health::{HealthMonitor, HealthReport, HealthStatus, SubsystemCheck};

#[test]
fn empty_probes_reports_healthy() {
    let monitor = HealthMonitor::new();
    let report = monitor.evaluate();

    assert_eq!(report.overall, HealthStatus::Healthy);
    assert!(report.checks.is_empty());
}

#[test]
fn monitor_default_starts_empty_and_healthy() {
    let monitor = HealthMonitor::default();
    let report = monitor.evaluate();

    assert_eq!(report.overall, HealthStatus::Healthy);
    assert!(report.checks.is_empty());
}

#[test]
fn all_healthy_subsystems_report_healthy() {
    let mut monitor = HealthMonitor::new();
    monitor.register(|| SubsystemCheck::new("audio", HealthStatus::Healthy, "sink ready"));
    monitor.register(|| SubsystemCheck::new("display", HealthStatus::Healthy, "60Hz locked"));
    monitor.register(|| SubsystemCheck::new("storage", HealthStatus::Healthy, "85% free"));
    monitor.register(|| SubsystemCheck::new("network", HealthStatus::Healthy, "link up"));

    let report = monitor.evaluate();

    assert_eq!(report.overall, HealthStatus::Healthy);
    assert_eq!(report.checks.len(), 4);

    assert_eq!(report.checks[0].name, "audio");
    assert_eq!(report.checks[0].status, HealthStatus::Healthy);
    assert_eq!(report.checks[0].detail, "sink ready");

    assert_eq!(report.checks[1].name, "display");
    assert_eq!(report.checks[1].status, HealthStatus::Healthy);
    assert_eq!(report.checks[1].detail, "60Hz locked");

    assert_eq!(report.checks[2].name, "storage");
    assert_eq!(report.checks[2].status, HealthStatus::Healthy);
    assert_eq!(report.checks[2].detail, "85% free");

    assert_eq!(report.checks[3].name, "network");
    assert_eq!(report.checks[3].status, HealthStatus::Healthy);
    assert_eq!(report.checks[3].detail, "link up");
}

#[test]
fn any_degraded_without_unhealthy_reports_degraded() {
    let mut monitor = HealthMonitor::new();
    monitor.register(|| SubsystemCheck::new("audio", HealthStatus::Healthy, "ok"));
    monitor.register(|| SubsystemCheck::new("display", HealthStatus::Degraded, "dropped frames"));
    monitor.register(|| SubsystemCheck::new("storage", HealthStatus::Healthy, "ok"));
    monitor.register(|| SubsystemCheck::new("network", HealthStatus::Healthy, "ok"));

    let report = monitor.evaluate();

    assert_eq!(report.overall, HealthStatus::Degraded);
    assert_eq!(report.checks.len(), 4);
}

#[test]
fn multiple_degraded_without_unhealthy_reports_degraded() {
    let mut monitor = HealthMonitor::new();
    monitor.register(|| SubsystemCheck::new("audio", HealthStatus::Degraded, "fallback route"));
    monitor.register(|| SubsystemCheck::new("display", HealthStatus::Healthy, "ok"));
    monitor.register(|| SubsystemCheck::new("storage", HealthStatus::Healthy, "ok"));
    monitor.register(|| SubsystemCheck::new("network", HealthStatus::Degraded, "high latency"));

    let report = monitor.evaluate();

    assert_eq!(report.overall, HealthStatus::Degraded);
    assert_eq!(report.checks.len(), 4);
}

#[test]
fn any_unhealthy_reports_unhealthy_over_healthy_and_degraded() {
    let mut monitor = HealthMonitor::new();
    monitor.register(|| SubsystemCheck::new("audio", HealthStatus::Healthy, "ok"));
    monitor.register(|| SubsystemCheck::new("display", HealthStatus::Degraded, "vsync missed"));
    monitor.register(|| SubsystemCheck::new("storage", HealthStatus::Unhealthy, "read-only fs"));
    monitor.register(|| SubsystemCheck::new("network", HealthStatus::Healthy, "ok"));

    let report = monitor.evaluate();

    assert_eq!(report.overall, HealthStatus::Unhealthy);
    assert_eq!(report.checks.len(), 4);
}

#[test]
fn all_unhealthy_subsystems_report_unhealthy() {
    let mut monitor = HealthMonitor::new();
    monitor.register(|| SubsystemCheck::new("audio", HealthStatus::Unhealthy, "no device"));
    monitor.register(|| SubsystemCheck::new("display", HealthStatus::Unhealthy, "no connector"));
    monitor.register(|| SubsystemCheck::new("storage", HealthStatus::Unhealthy, "unmounted"));
    monitor.register(|| SubsystemCheck::new("network", HealthStatus::Unhealthy, "offline"));

    let report = monitor.evaluate();

    assert_eq!(report.overall, HealthStatus::Unhealthy);
    assert_eq!(report.checks.len(), 4);
}

#[test]
fn health_report_from_checks_enforces_precedence_regardless_of_order() {
    assert_eq!(
        HealthReport::from_checks(vec![]).overall,
        HealthStatus::Healthy
    );

    assert_eq!(
        HealthReport::from_checks(vec![
            SubsystemCheck::new("audio", HealthStatus::Healthy, "ok"),
            SubsystemCheck::new("network", HealthStatus::Healthy, "ok"),
        ])
        .overall,
        HealthStatus::Healthy
    );

    assert_eq!(
        HealthReport::from_checks(vec![
            SubsystemCheck::new("display", HealthStatus::Degraded, "slow"),
            SubsystemCheck::new("audio", HealthStatus::Healthy, "ok"),
        ])
        .overall,
        HealthStatus::Degraded
    );

    assert_eq!(
        HealthReport::from_checks(vec![
            SubsystemCheck::new("storage", HealthStatus::Unhealthy, "full"),
            SubsystemCheck::new("display", HealthStatus::Degraded, "slow"),
            SubsystemCheck::new("audio", HealthStatus::Healthy, "ok"),
        ])
        .overall,
        HealthStatus::Unhealthy
    );
}

#[test]
fn probe_reevaluation_tracks_state_transitions_without_panicking() {
    let state = Arc::new(AtomicU8::new(0));
    let probe_state = Arc::clone(&state);

    let mut monitor = HealthMonitor::new();
    monitor.register(move || match probe_state.load(Ordering::SeqCst) {
        0 => SubsystemCheck::new("network", HealthStatus::Healthy, "online"),
        1 => SubsystemCheck::new("network", HealthStatus::Degraded, "packet loss"),
        _ => SubsystemCheck::new("network", HealthStatus::Unhealthy, "down"),
    });

    assert_eq!(monitor.evaluate().overall, HealthStatus::Healthy);

    state.store(1, Ordering::SeqCst);
    assert_eq!(monitor.evaluate().overall, HealthStatus::Degraded);

    state.store(2, Ordering::SeqCst);
    assert_eq!(monitor.evaluate().overall, HealthStatus::Unhealthy);

    state.store(0, Ordering::SeqCst);
    assert_eq!(monitor.evaluate().overall, HealthStatus::Healthy);
}

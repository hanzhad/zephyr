//! Typed subsystem health probes and aggregate reporting for the kernel.

use std::fmt;

/// Health state reported by a subsystem probe or aggregated across checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthStatus {
    /// Subsystem is operating normally.
    Healthy,
    /// Subsystem is functional but experiencing reduced capacity or quality.
    Degraded,
    /// Subsystem is unavailable or failing.
    Unhealthy,
}

impl HealthStatus {
    /// Returns the worse of `self` and `other` (`Unhealthy > Degraded > Healthy`).
    #[must_use]
    pub const fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unhealthy, _) | (_, Self::Unhealthy) => Self::Unhealthy,
            (Self::Degraded, _) | (_, Self::Degraded) => Self::Degraded,
            (Self::Healthy, Self::Healthy) => Self::Healthy,
        }
    }
}

/// Result produced by a single subsystem health probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubsystemCheck {
    /// Stable name identifying the subsystem.
    pub name: String,
    /// Current health status of the subsystem.
    pub status: HealthStatus,
    /// Human-readable status detail.
    pub detail: String,
}

impl SubsystemCheck {
    /// Creates a new subsystem health check result.
    #[must_use]
    pub fn new(name: impl Into<String>, status: HealthStatus, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status,
            detail: detail.into(),
        }
    }
}

/// Aggregated health report covering all registered subsystem checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthReport {
    /// Worst status across `checks`, or [`HealthStatus::Healthy`] when empty.
    pub overall: HealthStatus,
    /// Individual subsystem checks in evaluation order.
    pub checks: Vec<SubsystemCheck>,
}

impl HealthReport {
    /// Builds a [`HealthReport`] by aggregating `checks` using severity precedence
    /// (`Unhealthy > Degraded > Healthy`). An empty list reports [`HealthStatus::Healthy`].
    #[must_use]
    pub fn from_checks(checks: Vec<SubsystemCheck>) -> Self {
        let overall = checks
            .iter()
            .fold(HealthStatus::Healthy, |acc, check| acc.combine(check.status));
        Self { overall, checks }
    }
}

type HealthProbe = Box<dyn Fn() -> SubsystemCheck + Send + Sync + 'static>;

/// Registry of synchronous subsystem health probes that evaluates into a [`HealthReport`].
#[derive(Default)]
pub struct HealthMonitor {
    probes: Vec<HealthProbe>,
}

impl fmt::Debug for HealthMonitor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HealthMonitor")
            .field("probe_count", &self.probes.len())
            .finish()
    }
}

impl HealthMonitor {
    /// Creates an empty health monitor with no registered probes.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a probe closure to be invoked on each call to [`Self::evaluate`].
    pub fn register<F>(&mut self, probe: F)
    where
        F: Fn() -> SubsystemCheck + Send + Sync + 'static,
    {
        self.probes.push(Box::new(probe));
    }

    /// Evaluates every registered probe in registration order and returns the aggregate report.
    #[must_use]
    pub fn evaluate(&self) -> HealthReport {
        let checks = self.probes.iter().map(|probe| probe()).collect();
        HealthReport::from_checks(checks)
    }
}

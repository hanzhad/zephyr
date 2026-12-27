//! Injectable hardware `--smoke` probe gates for `KA-6`.

use crate::live::run_smoke;
use crate::{parse_args, AppMode, SmokeTarget};

const ALL_TARGETS: [SmokeTarget; 7] = [
    SmokeTarget::Compositor,
    SmokeTarget::DisplayHdmi,
    SmokeTarget::AudioHdmi,
    SmokeTarget::AudioJack,
    SmokeTarget::HalCec,
    SmokeTarget::HalInput,
    SmokeTarget::HalWifi,
];

/// Injectable hardware probes backing `--smoke <target|all>`.
pub trait SmokeProbes {
    fn mpv_compositor(&self) -> Result<String, String>;
    fn display_hdmi(&self) -> Result<String, String>;
    fn audio_hdmi(&self) -> Result<String, String>;
    fn audio_jack(&self) -> Result<String, String>;
    fn hal_cec(&self) -> Result<String, String>;
    fn hal_input(&self) -> Result<String, String>;
    fn hal_wifi(&self) -> Result<String, String>;
}

/// Result of running a single named hardware smoke probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeProbeOutcome {
    pub name: &'static str,
    pub target: SmokeTarget,
    pub result: Result<String, String>,
}

/// Aggregated result of running one or all hardware smoke probes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeSummary {
    pub outcomes: Vec<SmokeProbeOutcome>,
}

impl SmokeSummary {
    pub fn all_passed(&self) -> bool {
        !self.outcomes.is_empty() && self.outcomes.iter().all(|o| o.result.is_ok())
    }

    pub fn exit_code(&self) -> u8 {
        if self.all_passed() { 0 } else { 1 }
    }

    pub fn format_summary(&self) -> String {
        self.outcomes
            .iter()
            .map(|o| match &o.result {
                Ok(detail) => format!("PASS {}: {detail}", o.name),
                Err(err) => format!("FAIL {}: {err}", o.name),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn canonical_probe_name(target: SmokeTarget) -> &'static str {
    match target {
        SmokeTarget::Compositor => "mpv-compositor",
        SmokeTarget::DisplayHdmi => "display-hdmi",
        SmokeTarget::AudioHdmi => "audio-hdmi",
        SmokeTarget::AudioJack => "audio-jack",
        SmokeTarget::HalCec => "hal-cec",
        SmokeTarget::HalInput => "hal-input",
        SmokeTarget::HalWifi => "hal-wifi",
    }
}

/// Runs a single hardware smoke probe selected by `target`.
pub fn run_smoke_with_probes(target: SmokeTarget, probes: &dyn SmokeProbes) -> SmokeSummary {
    let result = match target {
        SmokeTarget::Compositor => probes.mpv_compositor(),
        SmokeTarget::DisplayHdmi => probes.display_hdmi(),
        SmokeTarget::AudioHdmi => probes.audio_hdmi(),
        SmokeTarget::AudioJack => probes.audio_jack(),
        SmokeTarget::HalCec => probes.hal_cec(),
        SmokeTarget::HalInput => probes.hal_input(),
        SmokeTarget::HalWifi => probes.hal_wifi(),
    };
    SmokeSummary {
        outcomes: vec![SmokeProbeOutcome { name: canonical_probe_name(target), target, result }],
    }
}

/// Runs all 7 hardware smoke probes in canonical order without short-circuiting.
pub fn run_smoke_all_with_probes(probes: &dyn SmokeProbes) -> SmokeSummary {
    let outcomes = ALL_TARGETS
        .into_iter()
        .map(|target| run_smoke_with_probes(target, probes).outcomes.remove(0))
        .collect();
    SmokeSummary { outcomes }
}

/// Parses `--smoke <target|all>` CLI arguments and dispatches to `probes`.
pub fn run_smoke_cli_with_probes(args: &[&str], probes: &dyn SmokeProbes) -> Result<SmokeSummary, String> {
    match parse_args(args)? {
        AppMode::SmokeAll => Ok(run_smoke_all_with_probes(probes)),
        AppMode::Smoke(target) => Ok(run_smoke_with_probes(target, probes)),
        other => Err(format!("expected --smoke <target|all>, got {other:?}")),
    }
}

/// Production [`SmokeProbes`] implementation delegating directly to [`run_smoke`].
#[derive(Debug, Default, Clone, Copy)]
pub struct RealSmokeProbes;

impl RealSmokeProbes {
    fn delegate(target: SmokeTarget) -> Result<String, String> {
        run_smoke(target)
            .map(|report| report.detail)
            .map_err(|err| err.to_string())
    }
}

impl SmokeProbes for RealSmokeProbes {
    fn mpv_compositor(&self) -> Result<String, String> {
        Self::delegate(SmokeTarget::Compositor)
    }

    fn display_hdmi(&self) -> Result<String, String> {
        Self::delegate(SmokeTarget::DisplayHdmi)
    }

    fn audio_hdmi(&self) -> Result<String, String> {
        Self::delegate(SmokeTarget::AudioHdmi)
    }

    fn audio_jack(&self) -> Result<String, String> {
        Self::delegate(SmokeTarget::AudioJack)
    }

    fn hal_cec(&self) -> Result<String, String> {
        Self::delegate(SmokeTarget::HalCec)
    }

    fn hal_input(&self) -> Result<String, String> {
        Self::delegate(SmokeTarget::HalInput)
    }

    fn hal_wifi(&self) -> Result<String, String> {
        Self::delegate(SmokeTarget::HalWifi)
    }
}
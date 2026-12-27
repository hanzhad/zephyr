//! Injectable hardware `--smoke` probe gates for `KA-6`.

use std::fs;
use std::path::PathBuf;

use compositor::{Compositor, CompositorMode};
use contracts::common::DeviceId;
use display_sim::SimDisplayOutput;
use hal_alsa::{AlsaPcmPort, LinuxAlsaBackend, ALSA_HDMI_CANDIDATES, ALSA_JACK_DEVICE};
use hal_cec::LinuxCecInput;
use hal_drm_egl::{DrmDisplayBackend, LinuxDrmBackend, RuntimeDrmGbmEglApi};
use hal_input::discover_event_paths;
use hal_wifi::{LinuxWifiStatus, WifiStatusPort};
#[cfg(unix)]
use player_mpv::LibMpvDriver;

use crate::{parse_args, AppMode, SmokeTarget};

const DEFAULT_DRM_CARD: &str = "/dev/dri/card0";
const DEFAULT_DRM_SYSFS: &str = "/sys/class/drm";
const DEFAULT_INPUT_DIR: &str = "/dev/input";
const PROC_NET_WIRELESS: &str = "/proc/net/wireless";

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

/// Production [`SmokeProbes`] implementation calling real HAL and `dlopen` probes.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealSmokeProbes;

impl SmokeProbes for RealSmokeProbes {
    fn mpv_compositor(&self) -> Result<String, String> {
        let mut compositor = Compositor::new(SimDisplayOutput::new());
        if compositor.mode() != CompositorMode::UiOnly {
            return Err(format!("expected initial UiOnly, got {:?}", compositor.mode()));
        }
        compositor.set_mode(CompositorMode::VideoOnly);
        if compositor.mode() != CompositorMode::VideoOnly {
            return Err("failed to transition compositor to VideoOnly".to_owned());
        }
        compositor.exit_to_ui_only(&[]).map_err(|e| format!("compositor exit_to_ui_only failed: {e:?}"))?;
        if compositor.mode() != CompositorMode::UiOnly || compositor.video_token().is_some() {
            return Err("compositor did not return cleanly to UiOnly".to_owned());
        }
        #[cfg(unix)]
        {
            let _driver = LibMpvDriver::open_default().map_err(|e| format!("libmpv.so.2 probe failed: {e}"))?;
            Ok("libmpv.so.2 loaded; compositor UiOnly->VideoOnly->UiOnly ok".to_owned())
        }
        #[cfg(not(unix))]
        Err("libmpv.so.2 probe requires Unix target".to_owned())
    }

    fn display_hdmi(&self) -> Result<String, String> {
        RuntimeDrmGbmEglApi::load().map_err(|e| format!("DRM/GBM/EGL dlopen failed: {e}"))?;
        let backend = LinuxDrmBackend::new(DEFAULT_DRM_CARD, DEFAULT_DRM_SYSFS);
        if !backend.is_connected() {
            return Err(format!("no connected DRM connector on {DEFAULT_DRM_CARD}"));
        }
        let vp = backend.viewport();
        Ok(format!("{DEFAULT_DRM_CARD}: {}x{} epoch={} modes={}", vp.width, vp.height, vp.surface_epoch, backend.modes().len()))
    }

    fn audio_hdmi(&self) -> Result<String, String> {
        for candidate in ALSA_HDMI_CANDIDATES {
            let backend = LinuxAlsaBackend::new(*candidate);
            if backend.is_available(&DeviceId((*candidate).to_owned())) {
                return Ok(format!("{candidate} available"));
            }
        }
        Err(format!("no ALSA HDMI device available (checked {})", ALSA_HDMI_CANDIDATES.join(", ")))
    }

    fn audio_jack(&self) -> Result<String, String> {
        let backend = LinuxAlsaBackend::new(ALSA_JACK_DEVICE);
        if backend.is_available(&DeviceId(ALSA_JACK_DEVICE.to_owned())) {
            Ok(format!("{ALSA_JACK_DEVICE} available"))
        } else {
            Err(format!("{ALSA_JACK_DEVICE} unavailable"))
        }
    }

    fn hal_cec(&self) -> Result<String, String> {
        let Some(device_path) = std::env::var_os("ZEPHYR_CEC_DEVICE") else {
            return Err("CEC device path not configured (set ZEPHYR_CEC_DEVICE)".to_owned());
        };
        let path = PathBuf::from(device_path);
        let cec = LinuxCecInput::probe(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(format!("probed {}", cec.device_path().display()))
    }

    fn hal_input(&self) -> Result<String, String> {
        let paths = discover_event_paths(DEFAULT_INPUT_DIR).map_err(|e| format!("{DEFAULT_INPUT_DIR}: {e}"))?;
        if paths.is_empty() {
            return Err(format!("no /dev/input/event* devices found in {DEFAULT_INPUT_DIR}"));
        }
        Ok(format!("discovered {} event device(s) (first={})", paths.len(), paths[0].display()))
    }

    fn hal_wifi(&self) -> Result<String, String> {
        let content = fs::read_to_string(PROC_NET_WIRELESS).map_err(|e| format!("{PROC_NET_WIRELESS}: {e}"))?;
        let status = LinuxWifiStatus::default_linux().status();
        Ok(format!("{PROC_NET_WIRELESS} ({} lines); {status:?}", content.lines().count()))
    }
}

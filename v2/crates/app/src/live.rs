//! Live runtime and real Linux hardware smoke-test dispatch.

use std::fmt;
use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};

use contracts::common::{DeviceId, RectU32};
use contracts::display::{ColorRgba, DrawOp, UiFrame, ViewportSpec};
use display_sim::SimDisplayOutput;
use hal_alsa::{generate_sine_440hz_pcm, AlsaPcmPort, LinuxAlsaBackend};
use hal_cec::LinuxCecInput;
use hal_drm_egl::{DrmDisplayBackend, LinuxDrmBackend, LinuxFbScanout};
use hal_input::LinuxEvdevInput;
use hal_wifi::{LinuxWifiStatus, WifiStatusPort};
use kernel_transport_ws::WsServer;
#[cfg(target_os = "linux")]
use player_mpv::LinuxMpvDriver;
use ui_screen_tv::{TvScreen, TvScreenHost};

use crate::remote_html::REMOTE_HTML;
use crate::SmokeTarget;

const DEFAULT_DRM_CARD: &str = "/dev/dri/card0";
const DEFAULT_DRM_SYSFS: &str = "/sys/class/drm";
const DEFAULT_EVDEV_DEVICE: &str = "/dev/input/event0";
/// Candidate ALSA HDMI devices tried in order (Pi 3B+ first, then Pi 4).
pub const ALSA_HDMI_CANDIDATES: &[&str] = &["plughw:vc4hdmi", "plughw:vc4hdmi0"];
const DEFAULT_ALSA_JACK: &str = "hw:Headphones";
#[cfg(target_os = "linux")]
const DEFAULT_MPV_IPC: &str = "/tmp/zephyr-mpv.sock";
const HEADLESS_WIDTH: u32 = 320;
const HEADLESS_HEIGHT: u32 = 180;
const MAX_FOCUS_INDEX: usize = 3;
const INITIAL_VOLUME: u8 = 65;

const LIVE_BG: ColorRgba = ColorRgba { r: 10, g: 14, b: 22, a: 255 };
const LIVE_ACCENT: ColorRgba = ColorRgba { r: 86, g: 156, b: 255, a: 255 };
const LIVE_FOCUS: ColorRgba = ColorRgba { r: 124, g: 184, b: 255, a: 255 };
const LIVE_MUTED: ColorRgba = ColorRgba { r: 120, g: 132, b: 152, a: 255 };
const LIVE_TRACK: ColorRgba = ColorRgba { r: 30, g: 38, b: 54, a: 255 };

/// Errors returned by live mode startup and hardware smoke dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    /// Required hardware device or subsystem is unavailable on this host.
    Unavailable {
        target: &'static str,
        reason: String,
    },
    /// I/O or backend operation failed.
    Backend {
        target: &'static str,
        reason: String,
    },
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable { target, reason } => write!(f, "{target} unavailable: {reason}"),
            Self::Backend { target, reason } => write!(f, "{target} failed: {reason}"),
        }
    }
}

impl std::error::Error for AppError {}

/// Structured result returned by [`run_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub target: SmokeTarget,
    pub detail: String,
}

struct LiveState {
    screen: TvScreen,
    focus_index: usize,
    volume: u8,
    muted: bool,
    playback: &'static str,
    frame_id: u64,
    presented_frames: u64,
    fb_scanout: Option<LinuxFbScanout>,
    display: SimDisplayOutput,
    screens: TvScreenHost,
}

impl LiveState {
    fn new(fb_scanout: Option<LinuxFbScanout>) -> Self {
        let (width, height) = fb_scanout
            .as_ref()
            .map(|fb| (fb.width(), fb.height()))
            .unwrap_or((HEADLESS_WIDTH, HEADLESS_HEIGHT));
        let viewport = ViewportSpec {
            width,
            height,
            surface_epoch: 0,
        };
        Self {
            screen: TvScreen::Home,
            focus_index: 0,
            volume: INITIAL_VOLUME,
            muted: false,
            playback: "stopped",
            frame_id: 1,
            presented_frames: 0,
            fb_scanout,
            display: SimDisplayOutput::with_dimensions(width, height),
            screens: TvScreenHost::new(viewport),
        }
    }

    fn render_and_present(&mut self) -> Result<(), String> {
        self.display.clear(LIVE_BG);
        let mut frame = self.screens.build_frame(self.screen, self.frame_id);
        append_live_overlay(
            &mut frame,
            self.focus_index,
            self.volume,
            self.muted,
            self.display.width(),
            self.display.height(),
        );
        self.display
            .render_frame(&frame)
            .map_err(|err| format!("render frame failed: {err:?}"))?;
        if let Some(ref mut fb) = self.fb_scanout {
            let pixels = self.display.pixels();
            fb.present_rgba(fb.width(), fb.height(), &pixels)
                .map_err(|err| format!("framebuffer present failed: {err}"))?;
        }
        self.frame_id = self.frame_id.saturating_add(1);
        self.presented_frames = self.presented_frames.saturating_add(1);
        Ok(())
    }

    fn apply_key(&mut self, key: &str) -> bool {
        match key {
            "Up" | "Left" => self.focus_index = self.focus_index.saturating_sub(1),
            "Down" | "Right" => self.focus_index = (self.focus_index + 1).min(MAX_FOCUS_INDEX),
            "Select" => match self.screen {
                TvScreen::Home => {
                    self.screen = match self.focus_index {
                        0 => TvScreen::Catalog,
                        1 => TvScreen::Search,
                        2 => TvScreen::Settings,
                        _ => TvScreen::Player,
                    };
                    self.focus_index = 0;
                }
                TvScreen::Catalog | TvScreen::Search => {
                    self.screen = TvScreen::Player;
                    self.playback = "playing";
                }
                TvScreen::Settings => {}
                TvScreen::Player => {
                    self.playback = if self.playback == "playing" {
                        "paused"
                    } else {
                        "playing"
                    };
                }
            },
            "Back" => {
                if self.screen != TvScreen::Home {
                    self.screen = TvScreen::Home;
                }
                self.focus_index = 0;
            }
            "Home" => {
                self.screen = TvScreen::Home;
                self.focus_index = 0;
            }
            "Play" => {
                self.playback = "playing";
                self.screen = TvScreen::Player;
            }
            "Pause" => self.playback = "paused",
            "Stop" => {
                self.playback = "stopped";
                if self.screen == TvScreen::Player {
                    self.screen = TvScreen::Home;
                }
            }
            "VolUp" => {
                self.volume = self.volume.saturating_add(5).min(100);
                self.muted = false;
            }
            "VolDown" => self.volume = self.volume.saturating_sub(5),
            "Mute" => self.muted = !self.muted,
            _ => return false,
        }
        true
    }

    fn state_json(&self, last_key: &str) -> String {
        let screen = screen_slug(self.screen);
        format!(
            r#"{{"type":"state","screen":"{screen}","focus":{},"volume":{},"muted":{},"playback":"{}","frames":{},"lastKey":"{last_key}"}}"#,
            self.focus_index, self.volume, self.muted, self.playback, self.presented_frames
        )
    }
}

/// Live runtime owning the embedded Phone Remote HTTP/WebSocket server,
/// TV screen state, and optional Linux framebuffer scanout.
pub struct LiveRuntime {
    server: WsServer,
    state: Arc<Mutex<LiveState>>,
    fb_summary: String,
}

impl LiveRuntime {
    /// Ensures `data_dir` exists, renders the initial `TvScreen::Home` frame,
    /// and starts the HTTP/WebSocket remote server on `bind_addr`.
    pub fn start(
        bind_addr: &str,
        data_dir: &Path,
        fb_scanout: Option<LinuxFbScanout>,
    ) -> Result<Self, AppError> {
        fs::create_dir_all(data_dir).map_err(|err| AppError::Backend {
            target: "live",
            reason: format!("failed to create data dir {}: {err}", data_dir.display()),
        })?;

        let fb_summary = fb_scanout
            .as_ref()
            .map(|fb| format!("fb={}x{}@{}bpp", fb.width(), fb.height(), fb.bpp()))
            .unwrap_or_else(|| "fb=absent".to_owned());

        let mut initial_state = LiveState::new(fb_scanout);
        initial_state
            .render_and_present()
            .map_err(|reason| AppError::Backend {
                target: "live",
                reason,
            })?;

        let state = Arc::new(Mutex::new(initial_state));
        let handler_state = Arc::clone(&state);
        let on_message: Arc<dyn Fn(&str) -> Vec<String> + Send + Sync> = Arc::new(move |raw| {
            let Some(key) = extract_json_key(raw) else {
                return vec![r#"{"type":"error","message":"missing key command"}"#.to_owned()];
            };
            let mut guard = handler_state.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.apply_key(key) {
                return vec![r#"{"type":"error","message":"unknown key command"}"#.to_owned()];
            }
            if let Err(err) = guard.render_and_present() {
                return vec![format!(r#"{{"type":"error","message":"{err}"}}"#)];
            }
            vec![guard.state_json(key)]
        });

        let server = WsServer::bind_with_handler(bind_addr, REMOTE_HTML.to_owned(), on_message)
            .map_err(|err| AppError::Backend {
                target: "live",
                reason: format!("failed to bind websocket server on {bind_addr}: {err}"),
            })?;

        Ok(Self {
            server,
            state,
            fb_summary,
        })
    }

    /// Returns the local socket address bound by the HTTP/WebSocket server.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.server.local_addr()
    }

    /// Returns the total number of frames rendered and presented.
    pub fn presented_frames(&self) -> u64 {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.presented_frames
    }

    /// Returns a human-readable framebuffer summary (`fb=WxH@Bbpp` or `fb=absent`).
    pub fn fb_summary(&self) -> &str {
        &self.fb_summary
    }

    /// Stops the HTTP/WebSocket server cleanly.
    pub fn shutdown(self) {
        self.server.shutdown();
    }
}

fn screen_slug(screen: TvScreen) -> &'static str {
    match screen {
        TvScreen::Home => "home",
        TvScreen::Catalog => "catalog",
        TvScreen::Search => "search",
        TvScreen::Settings => "settings",
        TvScreen::Player => "player",
    }
}

fn append_live_overlay(
    frame: &mut UiFrame,
    focus_index: usize,
    volume: u8,
    muted: bool,
    w: u32,
    h: u32,
) {
    if w == 0 || h == 0 {
        return;
    }
    let bar_h = (h / 40).max(2).min(h);
    frame.ops.push(DrawOp::Rect {
        dst: RectU32 {
            x: 0,
            y: 0,
            width: w,
            height: bar_h,
        },
        color: LIVE_ACCENT,
        radius: 0.0,
    });

    let pad_x = w / 24;
    let span_w = w.saturating_sub(pad_x * 2).max(1);
    let slot_w = (span_w / 4).max(1);
    let focus_x = (pad_x + (focus_index.min(MAX_FOCUS_INDEX) as u32) * slot_w).min(w - 1);
    let focus_y = (h * 4 / 5).min(h - 1);
    let focus_w = slot_w.saturating_sub((w / 80).max(1)).max(1).min(w - focus_x);
    let focus_h = (h / 36).max(2).min(h - focus_y);
    frame.ops.push(DrawOp::Rect {
        dst: RectU32 {
            x: focus_x,
            y: focus_y,
            width: focus_w,
            height: focus_h,
        },
        color: LIVE_FOCUS,
        radius: 0.0,
    });

    let vol_w = (w / 5).max(4).min(w);
    let vol_h = (h / 60).max(2).min(h);
    let vol_x = w.saturating_sub(pad_x + vol_w);
    let vol_y = h.saturating_sub(vol_h + (h / 48).max(1));
    frame.ops.push(DrawOp::Rect {
        dst: RectU32 {
            x: vol_x,
            y: vol_y,
            width: vol_w,
            height: vol_h,
        },
        color: LIVE_TRACK,
        radius: 0.0,
    });
    let fill_w = (vol_w * u32::from(volume) / 100).max(1).min(vol_w);
    frame.ops.push(DrawOp::Rect {
        dst: RectU32 {
            x: vol_x,
            y: vol_y,
            width: fill_w,
            height: vol_h,
        },
        color: if muted { LIVE_MUTED } else { LIVE_ACCENT },
        radius: 0.0,
    });
}

fn extract_json_key(raw: &str) -> Option<&str> {
    let idx = raw.find("\"key\"")?;
    let rest = raw[idx + 5..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// Dispatches a hardware smoke test to the real Linux backend for `target`.
///
/// Missing hardware devices return structured [`AppError`] values without panicking.
pub fn run_smoke(target: SmokeTarget) -> Result<SmokeReport, AppError> {
    match target {
        SmokeTarget::AudioHdmi => run_audio_smoke_candidates(target, ALSA_HDMI_CANDIDATES),
        SmokeTarget::AudioJack => run_audio_smoke(target, DEFAULT_ALSA_JACK),
        SmokeTarget::DisplayHdmi => run_display_smoke(target),
        SmokeTarget::Compositor => run_compositor_smoke(target),
        SmokeTarget::HalCec => run_cec_smoke(target),
        SmokeTarget::HalInput => run_input_smoke(target),
        SmokeTarget::HalWifi => Ok(run_wifi_smoke(target)),
    }
}

/// Ensures `data_dir` exists and binds the live [`WsServer`] on `bind_addr`.
pub fn start_live_server(bind_addr: &str, data_dir: &Path) -> Result<WsServer, AppError> {
    fs::create_dir_all(data_dir).map_err(|err| AppError::Backend {
        target: "live",
        reason: format!("failed to create data dir {}: {err}", data_dir.display()),
    })?;
    WsServer::bind(bind_addr).map_err(|err| AppError::Backend {
        target: "live",
        reason: format!("failed to bind websocket server on {bind_addr}: {err}"),
    })
}

/// Runs audio smoke checks against `candidates` in order, returning the first success.
///
/// Returns [`AppError::Backend`] when `candidates` is empty or every candidate fails.
pub fn run_audio_smoke_candidates(
    target: SmokeTarget,
    candidates: &[&str],
) -> Result<SmokeReport, AppError> {
    if candidates.is_empty() {
        return Err(AppError::Backend {
            target: target.as_str(),
            reason: "no ALSA candidate devices provided".to_owned(),
        });
    }
    let mut failures = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        match run_audio_smoke(target, candidate) {
            Ok(report) => return Ok(report),
            Err(err) => failures.push(err.to_string()),
        }
    }
    Err(AppError::Backend {
        target: target.as_str(),
        reason: failures.join("; "),
    })
}

fn run_audio_smoke(target: SmokeTarget, device_name: &str) -> Result<SmokeReport, AppError> {
    let backend = LinuxAlsaBackend::new(device_name);
    let device_id = DeviceId(device_name.to_owned());
    let samples = generate_sine_440hz_pcm(48_000, 100, 8_000);

    backend
        .open(&device_id, 48_000, 1)
        .map_err(|err| AppError::Unavailable {
            target: target.as_str(),
            reason: format!("{device_name}: {err:?}"),
        })?;
    let written = backend
        .write_frames(&device_id, &samples)
        .map_err(|err| {
            let _ = backend.close(&device_id);
            AppError::Backend {
                target: target.as_str(),
                reason: format!("{device_name} write failed: {err:?}"),
            }
        })?;
    backend.close(&device_id).map_err(|err| AppError::Backend {
        target: target.as_str(),
        reason: format!("{device_name} close failed: {err:?}"),
    })?;

    Ok(SmokeReport {
        target,
        detail: format!("{device_name}: wrote {written} PCM frames"),
    })
}

fn run_display_smoke(target: SmokeTarget) -> Result<SmokeReport, AppError> {
    let backend = LinuxDrmBackend::new(DEFAULT_DRM_CARD, DEFAULT_DRM_SYSFS);
    if !backend.is_connected() {
        return Err(AppError::Unavailable {
            target: target.as_str(),
            reason: format!("no connected DRM connector on {DEFAULT_DRM_CARD}"),
        });
    }
    let vp = backend.viewport();
    Ok(SmokeReport {
        target,
        detail: format!(
            "{DEFAULT_DRM_CARD}: {}x{} epoch={} modes={}",
            vp.width,
            vp.height,
            vp.surface_epoch,
            backend.modes().len()
        ),
    })
}

fn run_compositor_smoke(target: SmokeTarget) -> Result<SmokeReport, AppError> {
    let backend = LinuxDrmBackend::new(DEFAULT_DRM_CARD, DEFAULT_DRM_SYSFS);
    if !backend.is_connected() {
        return Err(AppError::Unavailable {
            target: target.as_str(),
            reason: format!("no connected DRM connector on {DEFAULT_DRM_CARD}"),
        });
    }
    let vp = backend.viewport();
    backend
        .swap_buffers(vp.surface_epoch)
        .map_err(|err| AppError::Backend {
            target: target.as_str(),
            reason: format!("DRM swap failed: {err:?}"),
        })?;

    #[cfg(target_os = "linux")]
    let mpv_state = match LinuxMpvDriver::connect_ipc(DEFAULT_MPV_IPC) {
        Ok(_) => "mpv-ipc=connected",
        Err(_) => "mpv-ipc=absent",
    };
    #[cfg(not(target_os = "linux"))]
    let mpv_state = "mpv-ipc=unsupported";

    Ok(SmokeReport {
        target,
        detail: format!(
            "{DEFAULT_DRM_CARD}: swaps={} {mpv_state}",
            backend.swap_count()
        ),
    })
}

fn run_cec_smoke(target: SmokeTarget) -> Result<SmokeReport, AppError> {
    let Some(device_path) = std::env::var_os("ZEPHYR_CEC_DEVICE") else {
        return Err(AppError::Unavailable {
            target: target.as_str(),
            reason: "CEC device path not configured (set ZEPHYR_CEC_DEVICE)".to_owned(),
        });
    };
    let cec = LinuxCecInput::probe(device_path).map_err(|err| AppError::Unavailable {
        target: target.as_str(),
        reason: err.to_string(),
    })?;
    Ok(SmokeReport {
        target,
        detail: format!("probed {}", cec.device_path().display()),
    })
}

fn run_input_smoke(target: SmokeTarget) -> Result<SmokeReport, AppError> {
    let _input =
        LinuxEvdevInput::open(DEFAULT_EVDEV_DEVICE).map_err(|err| AppError::Unavailable {
            target: target.as_str(),
            reason: format!("{DEFAULT_EVDEV_DEVICE}: {err}"),
        })?;
    Ok(SmokeReport {
        target,
        detail: format!("opened {DEFAULT_EVDEV_DEVICE}"),
    })
}

fn run_wifi_smoke(target: SmokeTarget) -> SmokeReport {
    let status = LinuxWifiStatus::default_linux().status();
    SmokeReport {
        target,
        detail: format!("{status:?}"),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct PathGuard(Option<std::ffi::OsString>);

    impl Drop for PathGuard {
        fn drop(&mut self) {
            if let Some(prev) = self.0.take() {
                std::env::set_var("PATH", prev);
            } else {
                std::env::remove_var("PATH");
            }
        }
    }

    #[test]
    fn run_audio_smoke_succeeds_with_stub_aplay_without_drain() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let tmp_dir = std::env::temp_dir().join(format!("zephyr-app-aplay-stub-{stamp}"));
        fs::create_dir_all(&tmp_dir).expect("create temp dir");
        let stub = tmp_dir.join("aplay");
        fs::write(&stub, "#!/bin/sh\ncat >/dev/null\nexit 0\n").expect("write stub aplay");
        let mut perms = fs::metadata(&stub).expect("stub metadata").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&stub, perms).expect("chmod stub aplay");

        let prev_path = std::env::var_os("PATH");
        let mut new_path = tmp_dir.as_os_str().to_owned();
        if let Some(ref existing) = prev_path {
            new_path.push(":");
            new_path.push(existing);
        }
        let _guard = PathGuard(prev_path);
        std::env::set_var("PATH", new_path);

        let report = run_audio_smoke(SmokeTarget::AudioHdmi, "stub:hdmi")
            .expect("run_audio_smoke should succeed with stub aplay");
        assert_eq!(report.target, SmokeTarget::AudioHdmi);
        assert!(report.detail.contains("wrote 4800 PCM frames"), "got {}", report.detail);

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}

//! Live runtime and real Linux hardware smoke-test dispatch.

use std::fmt;
use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use catalog_sqlite::SqliteCatalogStore;
use contracts::common::{DeviceId, KeyCode, PlaybackGen, RectU32};
use contracts::data::DataError;
use contracts::display::{ColorRgba, DrawOp, UiFrame, ViewportSpec};
use contracts::kernel::{AudioControlCmd, ClientCommand};
use display_sim::SimDisplayOutput;
use hal_alsa::{generate_sine_440hz_pcm, AlsaPcmPort, LinuxAlsaBackend};
use hal_cec::{CecError, CecInputPort, LinuxCecInput};
use hal_drm_egl::{DrmDisplayBackend, LinuxDrmBackend, LinuxFbScanout};
use hal_input::{EvdevInputPort, LinuxEvdevInput};
use hal_wifi::{LinuxWifiStatus, WifiStatusPort};
use kernel_transport_ws::{
    decode_command_frame, extract_raw_query_param, CatalogHttpPort, FrameError, HttpResponse,
    WsServer, WsServerConfig,
};
#[cfg(target_os = "linux")]
use player_mpv::LinuxMpvDriver;
use ui_screen_tv::{TvScreen, TvScreenHost};
use userstate_sqlite::SqliteUserStateStore;

use crate::live_media::{
    open_default_cec_port, open_default_evdev_port, open_default_media_port, LiveMediaPort,
};
use crate::SmokeTarget;

const DEFAULT_DRM_CARD: &str = "/dev/dri/card0";
const DEFAULT_DRM_SYSFS: &str = "/sys/class/drm";
const DEFAULT_EVDEV_DEVICE: &str = "/dev/input/event0";
/// Candidate ALSA HDMI devices tried in order (Pi 3B+ first, then Pi 4).
pub const ALSA_HDMI_CANDIDATES: &[&str] = &["plughw:vc4hdmi", "plughw:vc4hdmi0"];
const DEFAULT_ALSA_JACK: &str = "hw:Headphones";
#[cfg(target_os = "linux")]
const DEFAULT_MPV_IPC: &str = "/tmp/zephyr-mpv.sock";
const DEFAULT_V1_DATA_DIR: &str = "/var/lib/zephyr";
const DEFAULT_SEARCH_LIMIT: usize = 50;
const HEADLESS_WIDTH: u32 = 320;
const HEADLESS_HEIGHT: u32 = 180;
const MAX_FOCUS_INDEX: usize = 3;
const INITIAL_VOLUME: u8 = 65;
const DEFAULT_PLAY_URL: &str = "zephyr://live/default";
const INPUT_POLL_INTERVAL: Duration = Duration::from_millis(10);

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

enum MediaAction {
    LoadUrl {
        url: String,
        gen: PlaybackGen,
    },
    SetPaused {
        paused: bool,
        prev_playback: &'static str,
    },
    StopNonblocking,
    SetVolume(u8),
    SetMuted(bool),
}

struct LiveState {
    screen: TvScreen,
    focus_index: usize,
    volume: u8,
    muted: bool,
    playback: &'static str,
    playback_gen: PlaybackGen,
    frame_id: u64,
    presented_frames: u64,
    fb_scanout: Option<LinuxFbScanout>,
    display: SimDisplayOutput,
    screens: TvScreenHost,
    media: Arc<dyn LiveMediaPort>,
    on_present: Option<Arc<dyn Fn(&str, u64) + Send + Sync>>,
    #[cfg(test)]
    fail_next_render: bool,
}

impl LiveState {
    fn new(
        fb_scanout: Option<LinuxFbScanout>,
        media: Arc<dyn LiveMediaPort>,
        on_present: Option<Arc<dyn Fn(&str, u64) + Send + Sync>>,
    ) -> Self {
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
            playback_gen: PlaybackGen(0),
            frame_id: 1,
            presented_frames: 0,
            fb_scanout,
            display: SimDisplayOutput::with_dimensions(width, height),
            screens: TvScreenHost::new(viewport),
            media,
            on_present,
            #[cfg(test)]
            fail_next_render: false,
        }
    }

    fn next_playback_gen(&mut self) -> PlaybackGen {
        self.playback_gen = PlaybackGen(self.playback_gen.0.saturating_add(1));
        self.playback_gen
    }

    fn render_and_present(&mut self) -> Result<(), String> {
        #[cfg(test)]
        if self.fail_next_render {
            self.fail_next_render = false;
            return Err("injected render failure".to_owned());
        }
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
        let presented_id = self.frame_id;
        if let Some(ref hook) = self.on_present {
            hook(screen_slug(self.screen), presented_id);
        }
        self.frame_id = self.frame_id.saturating_add(1);
        self.presented_frames = self.presented_frames.saturating_add(1);
        Ok(())
    }

    fn dispatch_media_action(&mut self, action: Option<MediaAction>) -> Result<(), String> {
        let Some(action) = action else {
            return Ok(());
        };
        match action {
            MediaAction::LoadUrl { url, gen } => {
                if let Err(err) = self.media.load_url(&url, gen) {
                    self.playback = "stopped";
                    self.screen = TvScreen::Home;
                    return Err(err);
                }
                Ok(())
            }
            MediaAction::SetPaused {
                paused,
                prev_playback,
            } => {
                if let Err(err) = self.media.set_paused(paused) {
                    self.playback = prev_playback;
                    return Err(err);
                }
                Ok(())
            }
            MediaAction::StopNonblocking => self.media.stop_nonblocking(),
            MediaAction::SetVolume(vol) => self.media.set_volume(vol),
            MediaAction::SetMuted(muted) => self.media.set_muted(muted),
        }
    }

    /// HA-01: present the updated screen frame strictly BEFORE dispatching
    /// media side effects (notably `stop_nonblocking()`). Media dispatch still
    /// runs if presentation fails so playback state never drifts from mpv.
    fn present_and_dispatch(&mut self, action: Option<MediaAction>) -> Result<(), String> {
        let rolls_back_on_err = matches!(
            action,
            Some(MediaAction::LoadUrl { .. } | MediaAction::SetPaused { .. })
        );
        let render_res = self.render_and_present();
        let media_res = self.dispatch_media_action(action);
        if media_res.is_err() && rolls_back_on_err {
            let _ = self.render_and_present();
        }
        match (render_res, media_res) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(r), Ok(())) => Err(r),
            (Ok(()), Err(m)) => Err(m),
            (Err(r), Err(m)) => Err(format!("{r}; {m}")),
        }
    }

    fn apply_key(&mut self, key: &str) -> Option<Option<MediaAction>> {
        let action = match key {
            "Up" | "Left" => {
                self.focus_index = self.focus_index.saturating_sub(1);
                None
            }
            "Down" | "Right" => {
                self.focus_index = (self.focus_index + 1).min(MAX_FOCUS_INDEX);
                None
            }
            "Select" => match self.screen {
                TvScreen::Home => {
                    self.screen = match self.focus_index {
                        0 => TvScreen::Catalog,
                        1 => TvScreen::Search,
                        2 => TvScreen::Settings,
                        _ => TvScreen::Player,
                    };
                    self.focus_index = 0;
                    None
                }
                TvScreen::Catalog
                | TvScreen::Search
                | TvScreen::Channels
                | TvScreen::Movies
                | TvScreen::Detail => {
                    self.screen = TvScreen::Player;
                    self.playback = "playing";
                    let gen = self.next_playback_gen();
                    Some(MediaAction::LoadUrl {
                        url: DEFAULT_PLAY_URL.to_owned(),
                        gen,
                    })
                }
                TvScreen::Settings => None,
                TvScreen::Player | TvScreen::PlayerOsd => match self.playback {
                    "playing" => {
                        let prev_playback = self.playback;
                        self.playback = "paused";
                        Some(MediaAction::SetPaused {
                            paused: true,
                            prev_playback,
                        })
                    }
                    "paused" => {
                        let prev_playback = self.playback;
                        self.playback = "playing";
                        Some(MediaAction::SetPaused {
                            paused: false,
                            prev_playback,
                        })
                    }
                    _ => {
                        self.playback = "playing";
                        self.screen = TvScreen::Player;
                        let gen = self.next_playback_gen();
                        Some(MediaAction::LoadUrl {
                            url: DEFAULT_PLAY_URL.to_owned(),
                            gen,
                        })
                    }
                },
            },
            "Back" => {
                let was_player = matches!(self.screen, TvScreen::Player | TvScreen::PlayerOsd);
                if self.screen != TvScreen::Home {
                    self.screen = TvScreen::Home;
                }
                self.focus_index = 0;
                if was_player {
                    self.playback = "stopped";
                    Some(MediaAction::StopNonblocking)
                } else {
                    None
                }
            }
            "Home" | "home" => {
                self.screen = TvScreen::Home;
                self.focus_index = 0;
                if self.playback != "stopped" {
                    self.playback = "stopped";
                    Some(MediaAction::StopNonblocking)
                } else {
                    None
                }
            }
            "Play" => {
                self.playback = "playing";
                self.screen = TvScreen::Player;
                let gen = self.next_playback_gen();
                Some(MediaAction::LoadUrl {
                    url: DEFAULT_PLAY_URL.to_owned(),
                    gen,
                })
            }
            "Pause" => {
                let prev_playback = self.playback;
                self.playback = "paused";
                Some(MediaAction::SetPaused {
                    paused: true,
                    prev_playback,
                })
            }
            "PlayPause" => match self.playback {
                "playing" => {
                    let prev_playback = self.playback;
                    self.playback = "paused";
                    Some(MediaAction::SetPaused {
                        paused: true,
                        prev_playback,
                    })
                }
                "paused" => {
                    let prev_playback = self.playback;
                    self.playback = "playing";
                    self.screen = TvScreen::Player;
                    Some(MediaAction::SetPaused {
                        paused: false,
                        prev_playback,
                    })
                }
                _ => {
                    self.playback = "playing";
                    self.screen = TvScreen::Player;
                    let gen = self.next_playback_gen();
                    Some(MediaAction::LoadUrl {
                        url: DEFAULT_PLAY_URL.to_owned(),
                        gen,
                    })
                }
            },
            "Stop" => {
                self.playback = "stopped";
                if matches!(self.screen, TvScreen::Player | TvScreen::PlayerOsd) {
                    self.screen = TvScreen::Home;
                }
                Some(MediaAction::StopNonblocking)
            }
            "VolUp" | "VolumeUp" => {
                self.volume = self.volume.saturating_add(5).min(100);
                self.muted = false;
                Some(MediaAction::SetVolume(self.volume))
            }
            "VolDown" | "VolumeDown" => {
                self.volume = self.volume.saturating_sub(5);
                Some(MediaAction::SetVolume(self.volume))
            }
            "Mute" => {
                self.muted = !self.muted;
                Some(MediaAction::SetMuted(self.muted))
            }
            _ => return None,
        };
        Some(action)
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
    input_stop: Arc<AtomicBool>,
    input_thread: Option<JoinHandle<()>>,
    _catalog: Arc<SqliteCatalogStore>,
    _userstate: SqliteUserStateStore,
}

impl LiveRuntime {
    /// Ensures `data_dir` exists, renders the initial `TvScreen::Home` frame,
    /// and starts the HTTP/WebSocket remote server on `bind_addr` with default
    /// Linux media and hardware input backends (degrading gracefully if absent).
    pub fn start(
        bind_addr: &str,
        data_dir: &Path,
        fb_scanout: Option<LinuxFbScanout>,
    ) -> Result<Self, AppError> {
        Self::start_with_backends(
            bind_addr,
            data_dir,
            fb_scanout,
            open_default_media_port(),
            open_default_cec_port(),
            open_default_evdev_port(),
            None,
        )
    }

    /// Starts `LiveRuntime` with injected media playback, CEC/evdev input ports,
    /// and an optional presentation hook invoked right after each frame is presented.
    pub fn start_with_backends(
        bind_addr: &str,
        data_dir: &Path,
        fb_scanout: Option<LinuxFbScanout>,
        media: Arc<dyn LiveMediaPort>,
        cec: Arc<dyn CecInputPort>,
        evdev: Arc<dyn EvdevInputPort>,
        on_present: Option<Arc<dyn Fn(&str, u64) + Send + Sync>>,
    ) -> Result<Self, AppError> {
        fs::create_dir_all(data_dir).map_err(|err| AppError::Backend {
            target: "live",
            reason: format!("failed to create data dir {}: {err}", data_dir.display()),
        })?;

        let fb_summary = fb_scanout
            .as_ref()
            .map(|fb| format!("fb={}x{}@{}bpp", fb.width(), fb.height(), fb.bpp()))
            .unwrap_or_else(|| "fb=absent".to_owned());

        let mut initial_state = LiveState::new(fb_scanout, media, on_present);
        initial_state
            .render_and_present()
            .map_err(|reason| AppError::Backend {
                target: "live",
                reason,
            })?;

        let state = Arc::new(Mutex::new(initial_state));
        let handler_state = Arc::clone(&state);
        let on_message: Arc<dyn Fn(&str) -> Vec<String> + Send + Sync> = Arc::new(move |raw| {
            let cmd = match extract_ws_command(raw) {
                Ok(cmd) => cmd,
                Err(msg) => return vec![error_json(msg)],
            };
            let mut guard = handler_state.lock().unwrap_or_else(|e| e.into_inner());
            let (last_key, action) = match cmd {
                WsCommand::Key(key) => {
                    let Some(action) = guard.apply_key(key) else {
                        return vec![r#"{"type":"error","message":"unknown key command"}"#.to_owned()];
                    };
                    (key, action)
                }
                WsCommand::SetVolume(level) => {
                    guard.volume = level;
                    ("SetVolume", Some(MediaAction::SetVolume(level)))
                }
            };
            if let Err(err) = guard.present_and_dispatch(action) {
                return vec![error_json(&err)];
            }
            vec![guard.state_json(last_key)]
        });

        let catalog = Arc::new(
            SqliteCatalogStore::open(&data_dir.join("catalog.db")).map_err(|err| {
                AppError::Backend {
                    target: "live",
                    reason: format!("failed to open catalog.db: {err:?}"),
                }
            })?,
        );
        let userstate =
            SqliteUserStateStore::open(&data_dir.join("userstate.db")).map_err(|err| {
                AppError::Backend {
                    target: "live",
                    reason: format!("failed to open userstate.db: {err:?}"),
                }
            })?;
        import_v1_if_present(&catalog, &userstate)?;

        let pwa_html = load_ui_remote_pwa_html()?;
        let server = WsServer::bind_with_config(
            bind_addr,
            WsServerConfig {
                remote_html: Some(pwa_html),
                on_message: Some(on_message),
                catalog: Some(Arc::new(LiveCatalogHttpPort {
                    store: Arc::clone(&catalog),
                })),
                assets: None,
            },
        )
        .map_err(|err| AppError::Backend {
            target: "live",
            reason: format!("failed to bind websocket server on {bind_addr}: {err}"),
        })?;

        let input_stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&input_stop);
        let thread_state = Arc::clone(&state);
        let input_thread = std::thread::Builder::new()
            .name("zephyr-hw-input".to_owned())
            .spawn(move || {
                run_input_poll_loop(thread_stop, thread_state, cec, evdev);
            })
            .map_err(|err| AppError::Backend {
                target: "live",
                reason: format!("failed to spawn hardware input poller: {err}"),
            })?;

        Ok(Self {
            server,
            state,
            fb_summary,
            input_stop,
            input_thread: Some(input_thread),
            _catalog: catalog,
            _userstate: userstate,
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

    /// Stops the hardware input poller thread and HTTP/WebSocket server cleanly.
    pub fn shutdown(mut self) {
        self.input_stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.input_thread.take() {
            let _ = handle.join();
        }
        self.server.shutdown();
    }
}

fn dispatch_hardware_key(state: &Arc<Mutex<LiveState>>, key: KeyCode) {
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    let name = key_code_name(key);
    if let Some(action) = guard.apply_key(name) {
        if let Err(err) = guard.present_and_dispatch(action) {
            eprintln!("zephyr: hardware key error: {err}");
        }
    }
}

fn run_input_poll_loop(
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<LiveState>>,
    cec: Arc<dyn CecInputPort>,
    evdev: Arc<dyn EvdevInputPort>,
) {
    while !stop.load(Ordering::Relaxed) {
        let mut got_key = false;

        match cec.poll_key() {
            Ok(Some(key)) => {
                got_key = true;
                dispatch_hardware_key(&state, key);
            }
            Ok(None) | Err(CecError::Unavailable { .. }) | Err(CecError::Io { .. }) => {}
        }

        if let Some(key) = evdev.next_key() {
            got_key = true;
            dispatch_hardware_key(&state, key);
        }

        if !got_key && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(INPUT_POLL_INTERVAL);
        }
    }
}


struct LiveCatalogHttpPort {
    store: Arc<SqliteCatalogStore>,
}

impl LiveCatalogHttpPort {
    fn search_response(&self, q: &str) -> HttpResponse {
        match self.store.search(q, DEFAULT_SEARCH_LIMIT) {
            Ok(hits) => {
                let mut json = String::from("[");
                for (i, hit) in hits.iter().enumerate() {
                    if i > 0 {
                        json.push(',');
                    }
                    use std::fmt::Write as _;
                    let _ = write!(
                        json,
                        r#"{{"id":"{}","title":"{}","score":{}}}"#,
                        escape_json_string(&hit.id),
                        escape_json_string(&hit.title),
                        hit.score
                    );
                }
                json.push(']');
                HttpResponse::ok_json(json.into_bytes())
            }
            Err(err) => HttpResponse::new(
                500,
                "application/json",
                error_json(&format!("{err:?}")).into_bytes(),
            ),
        }
    }
}

impl CatalogHttpPort for LiveCatalogHttpPort {
    fn handle_catalog_get(&self, path: &str, query: &str) -> HttpResponse {
        if path != "/api/v1/catalog/search" {
            return HttpResponse::new(404, "application/json", br#"{"error":"not found"}"#.to_vec());
        }
        let q = extract_search_query(query);
        self.search_response(&q)
    }

    fn handle_catalog_get_raw(&self, path: &str, raw_query: &str) -> HttpResponse {
        if path != "/api/v1/catalog/search" {
            return HttpResponse::new(404, "application/json", br#"{"error":"not found"}"#.to_vec());
        }
        match extract_raw_query_param(raw_query, "q") {
            Ok(Some(q)) => self.search_response(&q),
            Ok(None) => self.search_response(""),
            Err(()) => HttpResponse::new(400, "text/plain", Vec::new()),
        }
    }
}

fn extract_search_query(query: &str) -> String {
    query.strip_prefix("q=").unwrap_or(query).to_owned()
}

fn resolve_v1_data_dir() -> Option<PathBuf> {
    if let Some(val) = std::env::var_os("ZEPHYR_V1_DATA_DIR").filter(|v| !v.is_empty()) {
        let dir = PathBuf::from(val);
        return dir.is_dir().then_some(dir);
    }
    let fallback = Path::new(DEFAULT_V1_DATA_DIR);
    fallback.is_dir().then(|| fallback.to_path_buf())
}

fn ignore_not_found<T>(res: Result<T, DataError>, db_name: &str) -> Result<(), AppError> {
    match res {
        Ok(_) | Err(DataError::NotFound { .. }) => Ok(()),
        Err(err) => Err(AppError::Backend {
            target: "live",
            reason: format!("failed to import V1 {db_name}: {err:?}"),
        }),
    }
}

fn import_v1_if_present(
    catalog: &SqliteCatalogStore,
    userstate: &SqliteUserStateStore,
) -> Result<(), AppError> {
    let Some(v1_dir) = resolve_v1_data_dir() else {
        return Ok(());
    };
    let sweettv_db = v1_dir.join("sweettv.db");
    if sweettv_db.is_file() {
        ignore_not_found(catalog.import_v1_sweettv(&sweettv_db), "sweettv.db")?;
    }
    let state_db = v1_dir.join("state.db");
    if state_db.is_file() {
        ignore_not_found(userstate.import_v1_state(&state_db), "state.db")?;
    }
    let qr_db = v1_dir.join("quick_resume.db");
    if qr_db.is_file() {
        ignore_not_found(userstate.import_v1_quick_resume(&qr_db), "quick_resume.db")?;
    }
    Ok(())
}

const EMBEDDED_UI_REMOTE_PWA_HTML: &str =
    include_str!("../../../ui/packages/ui-remote-pwa/index.html");

/// Resolves and reads the canonical `ui-remote-pwa` `index.html` asset.
///
/// Resolution order (independent of current working directory and build tree):
/// 1. Explicit `ZEPHYR_REMOTE_PWA_DIR` environment variable -> `<dir>/index.html`.
/// 2. Embedded canonical `v2/ui/packages/ui-remote-pwa/index.html` via `include_str!`.
///
/// Returns an [`AppError::Backend`] when `ZEPHYR_REMOTE_PWA_DIR` is explicitly set
/// and the asset cannot be found or is empty.
pub fn load_ui_remote_pwa_html() -> Result<String, AppError> {
    if let Some(dir) = std::env::var_os("ZEPHYR_REMOTE_PWA_DIR").filter(|v| !v.is_empty()) {
        let path = Path::new(&dir).join("index.html");
        let html = fs::read_to_string(&path).map_err(|err| AppError::Backend {
            target: "live",
            reason: format!(
                "failed to load ui-remote-pwa from ZEPHYR_REMOTE_PWA_DIR ({}): {err}",
                path.display()
            ),
        })?;
        if html.trim().is_empty() {
            return Err(AppError::Backend {
                target: "live",
                reason: format!("ui-remote-pwa asset is empty: {}", path.display()),
            });
        }
        return Ok(html);
    }

    Ok(EMBEDDED_UI_REMOTE_PWA_HTML.to_owned())
}

fn screen_slug(screen: TvScreen) -> &'static str {
    match screen {
        TvScreen::Home => "home",
        TvScreen::Channels => "channels",
        TvScreen::Movies => "movies",
        TvScreen::Detail => "detail",
        TvScreen::Catalog => "catalog",
        TvScreen::Search => "search",
        TvScreen::Settings => "settings",
        TvScreen::Player | TvScreen::PlayerOsd => "player",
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

fn escape_json_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn error_json(message: &str) -> String {
    format!(r#"{{"type":"error","message":"{}"}}"#, escape_json_string(message))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WsCommand<'a> {
    Key(&'a str),
    SetVolume(u8),
}

fn key_code_name(key: KeyCode) -> &'static str {
    match key {
        KeyCode::Up => "Up",
        KeyCode::Down => "Down",
        KeyCode::Left => "Left",
        KeyCode::Right => "Right",
        KeyCode::Select => "Select",
        KeyCode::Back => "Back",
        KeyCode::Home => "Home",
        KeyCode::PlayPause => "PlayPause",
        KeyCode::VolumeUp => "VolumeUp",
        KeyCode::VolumeDown => "VolumeDown",
        KeyCode::Mute => "Mute",
    }
}

/// Decodes a canonical v1 WebSocket command frame via [`decode_command_frame`],
/// falling back to the legacy flat `{"key":"..."}` shim only for non-v1 JSON
/// strings that omit `"protocol"`.
fn extract_ws_command(raw: &str) -> Result<WsCommand<'_>, &'static str> {
    match decode_command_frame(raw) {
        Ok(ClientCommand::HardwareKey(key)) => Ok(WsCommand::Key(key_code_name(key))),
        Ok(ClientCommand::AudioControl(AudioControlCmd::SetVolume { level_pct })) => {
            if level_pct > 100 {
                Err("volume level_pct out of range (0..=100)")
            } else {
                Ok(WsCommand::SetVolume(level_pct))
            }
        }
        Ok(_) => Err("unsupported command"),
        Err(FrameError::VersionMismatch { .. }) => Err("unsupported protocol version"),
        Err(FrameError::PayloadTooLarge { .. }) => Err("frame payload too large"),
        Err(FrameError::MalformedJson) => {
            if raw.contains("\"protocol\"") {
                Err("invalid command frame")
            } else {
                extract_json_key(raw)
                    .map(WsCommand::Key)
                    .ok_or("missing key command")
            }
        }
    }
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

fn parse_json_string<'a>(bytes: &[u8], raw: &'a str, mut i: usize) -> Option<(&'a str, usize)> {
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    let start = i;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = i.checked_add(2).filter(|&n| n <= bytes.len())?,
            b'"' => return Some((&raw[start..i], i + 1)),
            b if b < 0x20 => return None,
            _ => i += 1,
        }
    }
    None
}

fn skip_json_primitive(bytes: &[u8], raw: &str, i: usize) -> Option<usize> {
    if bytes.get(i) == Some(&b'"') {
        return parse_json_string(bytes, raw, i).map(|(_, next)| next);
    }
    let mut end = i;
    while end < bytes.len() && !matches!(bytes[end], b',' | b'}' | b' ' | b'\t' | b'\r' | b'\n') {
        if matches!(bytes[end], b'{' | b'[' | b']' | b'"') {
            return None;
        }
        end += 1;
    }
    let tok = &raw[i..end];
    (matches!(tok, "true" | "false" | "null") || (!tok.starts_with('+') && tok.parse::<f64>().is_ok()))
        .then_some(end)
}

/// Legacy flat `{"key":"..."}` extractor for non-v1 remote frames.
fn extract_json_key(raw: &str) -> Option<&str> {
    let bytes = raw.as_bytes();
    let mut i = skip_ws(bytes, 0);
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i = skip_ws(bytes, i + 1);
    if bytes.get(i) == Some(&b'}') {
        return None;
    }
    let mut legacy_key = None;
    loop {
        let (field, next) = parse_json_string(bytes, raw, i)?;
        i = skip_ws(bytes, next);
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i = skip_ws(bytes, i + 1);
        if field == "key" {
            let (val, next) = parse_json_string(bytes, raw, i)?;
            legacy_key = Some(val);
            i = skip_ws(bytes, next);
        } else {
            i = skip_ws(bytes, skip_json_primitive(bytes, raw, i)?);
        }
        match bytes.get(i) {
            Some(b',') => i = skip_ws(bytes, i + 1),
            Some(b'}') => {
                return (skip_ws(bytes, i + 1) == bytes.len())
                    .then_some(legacy_key)
                    .flatten();
            }
            _ => return None,
        }
    }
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
    run_audio_smoke_candidates_with(target, candidates, |dev| LinuxAlsaBackend::new(dev))
}

/// Runs audio smoke checks against `candidates` using an injectable backend factory.
pub fn run_audio_smoke_candidates_with<F, B>(
    target: SmokeTarget,
    candidates: &[&str],
    make_backend: F,
) -> Result<SmokeReport, AppError>
where
    F: Fn(&str) -> B,
    B: AlsaPcmPort,
{
    if candidates.is_empty() {
        return Err(AppError::Backend {
            target: target.as_str(),
            reason: "no ALSA candidate devices provided".to_owned(),
        });
    }
    let mut failures = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let backend = make_backend(candidate);
        match run_audio_smoke_with(target, candidate, &backend) {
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
    run_audio_smoke_with(target, device_name, &backend)
}

fn run_audio_smoke_with(
    target: SmokeTarget,
    device_name: &str,
    backend: &dyn AlsaPcmPort,
) -> Result<SmokeReport, AppError> {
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
    let device_path = std::env::var_os("ZEPHYR_CEC_DEVICE")
        .unwrap_or_else(|| std::ffi::OsString::from(hal_cec::DEFAULT_CEC_DEVICE));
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
    use contracts::os::AudioError;
    use hal_alsa::AlsaPcmSink;

    struct StubAlsaSink;

    impl AlsaPcmSink for StubAlsaSink {
        fn open(&self, _device_name: &str, _sample_rate_hz: u32, _channels: u16) -> Result<(), AudioError> {
            Ok(())
        }
        fn write_frames(&self, _device_name: &str, frames: &[i16]) -> Result<usize, AudioError> {
            Ok(frames.len())
        }
        fn drain(&self, _device_name: &str) -> Result<(), AudioError> {
            panic!("run_audio_smoke must not call drain")
        }
        fn close(&self, _device_name: &str) -> Result<(), AudioError> {
            Ok(())
        }
    }

    #[test]
    fn run_audio_smoke_succeeds_with_stub_alsa_sink_without_drain() {
        let backend = LinuxAlsaBackend::with_sink("stub:hdmi", Arc::new(StubAlsaSink));
        let report = run_audio_smoke_with(SmokeTarget::AudioHdmi, "stub:hdmi", &backend)
            .expect("run_audio_smoke_with should succeed with stub ALSA sink");
        assert_eq!(report.target, SmokeTarget::AudioHdmi);
        assert!(report.detail.contains("wrote 4800 PCM frames"), "got {}", report.detail);
    }

    #[test]
    fn error_json_escapes_quotes_backslashes_and_newlines() {
        let raw = "bad \"path\" at C:\\fb0\nline2\t\x01";
        let encoded = error_json(raw);
        assert_eq!(
            encoded,
            r#"{"type":"error","message":"bad \"path\" at C:\\fb0\nline2\t\u0001"}"#
        );
    }

    #[test]
    fn extract_json_key_accepts_valid_objects_and_rejects_malformed() {
        assert_eq!(extract_json_key(r#"{"key":"Down"}"#), Some("Down"));
        assert_eq!(
            extract_json_key(r#"  { "seq" : 1 , "key" : "Home" , "ok" : true }  "#),
            Some("Home")
        );
        assert_eq!(extract_json_key(r#"{"key":"Down""#), None);
        assert_eq!(extract_json_key(r#"garbage "key":"Down""#), None);
        assert_eq!(extract_json_key(r#"{"key":"Down"} trailing"#), None);
        assert_eq!(extract_json_key(r#"{"key":123}"#), None);
        assert_eq!(extract_json_key(r#"{"other":"val"}"#), None);
        assert_eq!(extract_json_key(r#"{}"#), None);
        assert_eq!(extract_json_key(r#"{"key":"Down",}"#), None);
    }

    struct StopCountingMedia {
        stops: std::sync::atomic::AtomicUsize,
        events: Arc<Mutex<Vec<&'static str>>>,
    }

    impl LiveMediaPort for StopCountingMedia {
        fn load_url(&self, _url: &str, _gen: PlaybackGen) -> Result<(), String> {
            Ok(())
        }
        fn set_paused(&self, _paused: bool) -> Result<(), String> {
            Ok(())
        }
        fn stop_nonblocking(&self) -> Result<(), String> {
            self.stops.fetch_add(1, Ordering::SeqCst);
            self.events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("stop_nonblocking");
            Ok(())
        }
        fn set_volume(&self, _volume: u8) -> Result<(), String> {
            Ok(())
        }
        fn set_muted(&self, _muted: bool) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn present_and_dispatch_runs_stop_nonblocking_even_when_render_fails() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let media = Arc::new(StopCountingMedia {
            stops: std::sync::atomic::AtomicUsize::new(0),
            events: Arc::clone(&events),
        });
        let hook_events = Arc::clone(&events);
        let on_present: Arc<dyn Fn(&str, u64) + Send + Sync> = Arc::new(move |_screen, _id| {
            hook_events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("present");
        });

        let mut state = LiveState::new(None, media.clone(), Some(on_present));
        assert!(state.apply_key("Play").is_some());
        state.fail_next_render = true;

        let action = state.apply_key("Stop").expect("Stop must be recognized");
        let res = state.present_and_dispatch(action);
        assert!(res.is_err(), "expected injected render error");
        assert_eq!(state.playback, "stopped");
        assert_eq!(media.stops.load(Ordering::SeqCst), 1);
        assert_eq!(
            *events.lock().unwrap_or_else(|e| e.into_inner()),
            vec!["stop_nonblocking"]
        );
    }

    #[test]
    fn dispatch_hardware_key_runs_stop_nonblocking_even_when_render_fails() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let media = Arc::new(StopCountingMedia {
            stops: std::sync::atomic::AtomicUsize::new(0),
            events: Arc::clone(&events),
        });
        let hook_events = Arc::clone(&events);
        let on_present: Arc<dyn Fn(&str, u64) + Send + Sync> = Arc::new(move |_screen, _id| {
            hook_events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("present");
        });

        let mut initial = LiveState::new(None, media.clone(), Some(on_present));
        assert!(initial.apply_key("Play").is_some());
        initial.fail_next_render = true;
        let state = Arc::new(Mutex::new(initial));

        dispatch_hardware_key(&state, KeyCode::Back);

        let guard = state.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(guard.playback, "stopped");
        assert_eq!(media.stops.load(Ordering::SeqCst), 1);
        assert_eq!(
            *events.lock().unwrap_or_else(|e| e.into_inner()),
            vec!["stop_nonblocking"]
        );
    }

    #[test]
    fn present_and_dispatch_preserves_ha01_present_before_stop_order() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let media = Arc::new(StopCountingMedia {
            stops: std::sync::atomic::AtomicUsize::new(0),
            events: Arc::clone(&events),
        });
        let hook_events = Arc::clone(&events);
        let on_present: Arc<dyn Fn(&str, u64) + Send + Sync> = Arc::new(move |_screen, _id| {
            hook_events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("present");
        });

        let mut state = LiveState::new(None, media.clone(), Some(on_present));
        assert!(state.apply_key("Play").is_some());

        let action = state.apply_key("Stop").expect("Stop must be recognized");
        state
            .present_and_dispatch(action)
            .expect("normal present_and_dispatch should succeed");
        assert_eq!(media.stops.load(Ordering::SeqCst), 1);
        assert_eq!(
            *events.lock().unwrap_or_else(|e| e.into_inner()),
            vec!["present", "stop_nonblocking"]
        );
    }
}

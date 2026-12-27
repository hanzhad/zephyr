//! Live runtime and real Linux hardware smoke-test dispatch.

use std::fmt;
use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use catalog::CatalogReadPort;
use catalog_sqlite::SqliteCatalogStore;
use contracts::common::{AssetId, AssetVariant, DeviceId, KeyCode, PlaybackGen};
use contracts::data::{AssetPixelReadPort, DataError, DecodedRgba};
use contracts::display::{ColorRgba, DisplaySurfacePort, UiFrame, ViewportSpec};
use contracts::provider::ProviderId;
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
use ui_scene_ir::FontAtlas;
use ui_screen_tv::{TvCardItem, TvScreen, TvScreenContent, TvScreenHost};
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
const DEFAULT_LIVE_URL: &str = "zephyr://live";
/// Default system font path loaded into [`FontAtlas`] when `ZEPHYR_FONT_PATH` is unset.
pub const DEFAULT_FONT_PATH: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";

const LIVE_BG: ColorRgba = ColorRgba { r: 10, g: 14, b: 22, a: 255 };

struct NoopAssets;

impl AssetPixelReadPort for NoopAssets {
    fn read_decoded_rgba(
        &self,
        _id: &AssetId,
        _variant: AssetVariant,
    ) -> Result<Option<DecodedRgba>, DataError> {
        Ok(None)
    }
}

fn resolve_font_path() -> PathBuf {
    std::env::var_os("ZEPHYR_FONT_PATH")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_FONT_PATH))
}

/// Loads a [`TvScreenHost`] backed by a `FontAtlas` parsed from `font_path`,
/// falling back gracefully to [`TvScreenHost::new`] when missing or unreadable.
pub fn load_tv_screen_host(viewport: ViewportSpec, font_path: Option<&Path>) -> TvScreenHost {
    if let Some(path) = font_path {
        if let Ok(bytes) = fs::read(path) {
            if let Ok(atlas) = FontAtlas::from_ttf_bytes(&bytes) {
                return TvScreenHost::with_font_atlas(viewport, atlas);
            }
        }
    }
    TvScreenHost::new(viewport)
}

/// Populates [`TvScreenContent`] from `catalog` (`sweettv` live/vod scopes) for `screen`.
pub fn build_screen_content(
    catalog: &SqliteCatalogStore,
    screen: TvScreen,
    focused_index: usize,
    volume: u8,
    muted: bool,
    playback_status: &str,
) -> TvScreenContent {
    let (section_title, scope) = match screen {
        TvScreen::Home => ("Home", Some("live")),
        TvScreen::Channels => ("Channels", Some("live")),
        TvScreen::Movies => ("Movies", Some("vod")),
        TvScreen::Catalog => ("Catalog", Some("vod")),
        TvScreen::Detail => ("Detail", None),
        TvScreen::Search => ("Search", None),
        TvScreen::Settings => ("Settings", None),
        TvScreen::Player | TvScreen::PlayerOsd => ("Player", None),
    };
    let items: Vec<TvCardItem> = scope
        .and_then(|s| catalog.list_items(&ProviderId("sweettv".to_owned()), s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|item| TvCardItem {
            id: item.id,
            title: item.title,
            subtitle: item.category.unwrap_or_default(),
        })
        .collect();
    let clamped_focus = if items.is_empty() {
        0
    } else {
        focused_index.min(items.len() - 1)
    };
    TvScreenContent {
        section_title: section_title.to_owned(),
        items,
        focused_index: clamped_focus,
        volume,
        muted,
        playback_status: playback_status.to_owned(),
        now_playing: None,
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MediaAction { None, Load(PlaybackGen), SetPaused(bool), Stop, SetVolume(u8, bool), SetMuted(bool) }

/// Mutable TV screen, catalog binding, and presentation state for live mode.
pub struct LiveState {
    screen: TvScreen,
    focus_index: usize,
    volume: u8,
    muted: bool,
    playback: &'static str,
    playback_gen: u64,
    frame_id: u64,
    presented_frames: u64,
    fb_scanout: Option<LinuxFbScanout>,
    catalog: Arc<SqliteCatalogStore>,
    media: Arc<dyn LiveMediaPort>,
    on_present: Option<Arc<dyn Fn(&str, u64) + Send + Sync>>,
    display: SimDisplayOutput,
    screens: TvScreenHost,
}

impl LiveState {
    fn new(
        fb_scanout: Option<LinuxFbScanout>,
        catalog: Arc<SqliteCatalogStore>,
        media: Arc<dyn LiveMediaPort>,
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
        let font_path = resolve_font_path();
        let screens = load_tv_screen_host(viewport, Some(&font_path));
        Self {
            screen: TvScreen::Home,
            focus_index: 0,
            volume: INITIAL_VOLUME,
            muted: false,
            playback: "stopped",
            playback_gen: 0,
            frame_id: 1,
            presented_frames: 0,
            fb_scanout,
            catalog,
            media,
            on_present: None,
            display: SimDisplayOutput::with_dimensions(width, height),
            screens,
        }
    }

    /// Creates a headless [`LiveState`] with an explicit viewport, catalog store, and font path.
    pub fn new_headless(
        width: u32,
        height: u32,
        catalog: Arc<SqliteCatalogStore>,
        font_path: Option<&Path>,
        media: Arc<dyn LiveMediaPort>,
    ) -> Self {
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
            playback_gen: 0,
            frame_id: 1,
            presented_frames: 0,
            fb_scanout: None,
            catalog,
            media,
            on_present: None,
            display: SimDisplayOutput::with_dimensions(width, height),
            screens: load_tv_screen_host(viewport, font_path),
        }
    }

    fn current_content(&self) -> TvScreenContent {
        build_screen_content(
            &self.catalog,
            self.screen,
            self.focus_index,
            self.volume,
            self.muted,
            self.playback,
        )
    }

    /// Renders the current screen with catalog content and font atlas onto `surface`.
    pub fn render_to_surface(
        &mut self,
        surface: &dyn DisplaySurfacePort,
    ) -> Result<UiFrame, String> {
        let content = self.current_content();
        self.screens.set_content(content);
        self.screens
            .render_screen(self.screen, self.frame_id, &NoopAssets, surface)
            .map_err(|err| format!("render frame failed: {err:?}"))
    }

    /// Renders the current screen via [`TvScreenHost::render_screen`] and presents it.
    pub fn render_and_present(&mut self) -> Result<(), String> {
        self.display.clear(LIVE_BG);
        let content = self.current_content();
        self.screens.set_content(content);
        self.screens
            .render_screen(self.screen, self.frame_id, &NoopAssets, &self.display)
            .map_err(|err| format!("render frame failed: {err:?}"))?;
        if let Some(ref mut fb) = self.fb_scanout {
            let pixels = self.display.pixels();
            fb.present_rgba(fb.width(), fb.height(), &pixels)
                .map_err(|err| format!("framebuffer present failed: {err}"))?;
        }
        self.frame_id = self.frame_id.saturating_add(1);
        self.presented_frames = self.presented_frames.saturating_add(1);
        if let Some(ref cb) = self.on_present {
            cb(screen_slug(self.screen), self.presented_frames);
        }
        Ok(())
    }

    /// Handles a remote/hardware key name, returning `true` when recognized.
    pub fn handle_key(&mut self, key: &str) -> bool {
        self.apply_key(key).is_some()
    }

    /// Returns the currently focused item index.
    pub fn focus_index(&self) -> usize {
        self.focus_index
    }

    /// Switches the active [`TvScreen`], resetting and clamping `focus_index`.
    pub fn set_screen(&mut self, screen: TvScreen) {
        if self.screen != screen {
            self.screen = screen;
            self.focus_index = 0;
        }
        self.focus_index = self.focus_index.min(self.max_focus_index());
    }

    /// Returns the number of frames presented so far.
    pub fn presented_frames(&self) -> u64 {
        self.presented_frames
    }

    fn snapshot(&self) -> (TvScreen, &'static str, u8, bool) { (self.screen, self.playback, self.volume, self.muted) }

    fn start_playback(&mut self) -> MediaAction {
        match self.playback {
            "stopped" => {
                self.playback_gen = self.playback_gen.saturating_add(1);
                self.playback = "playing";
                MediaAction::Load(PlaybackGen(self.playback_gen))
            }
            "paused" => { self.playback = "playing"; MediaAction::SetPaused(false) }
            _ => MediaAction::None,
        }
    }

    fn toggle_play_pause(&mut self) -> MediaAction {
        if self.playback == "playing" { self.playback = "paused"; MediaAction::SetPaused(true) } else { self.start_playback() }
    }

    fn switch_screen_stopping_playback(&mut self, target: TvScreen) -> MediaAction {
        let was_active = self.playback != "stopped";
        self.set_screen(target);
        self.focus_index = 0;
        self.playback = "stopped";
        if was_active { MediaAction::Stop } else { MediaAction::None }
    }

    fn exit_to_home(&mut self) -> MediaAction {
        self.switch_screen_stopping_playback(TvScreen::Home)
    }

    fn apply_set_volume(&mut self, level: u8) -> MediaAction {
        let unmute = self.muted;
        self.volume = level;
        self.muted = false;
        MediaAction::SetVolume(level, unmute)
    }

    fn dispatch_media(&self, action: MediaAction) -> Result<(), String> {
        match action {
            MediaAction::None => Ok(()),
            MediaAction::Load(gen) => self.media.load_url(DEFAULT_LIVE_URL, gen),
            MediaAction::SetPaused(paused) => self.media.set_paused(paused),
            MediaAction::Stop => self.media.stop_nonblocking(),
            MediaAction::SetVolume(v, unmute) => {
                self.media.set_volume(v)?;
                if unmute { self.media.set_muted(false)?; }
                Ok(())
            }
            MediaAction::SetMuted(muted) => self.media.set_muted(muted),
        }
    }

    fn present_and_dispatch(&mut self, snap: (TvScreen, &'static str, u8, bool), action: MediaAction) -> Result<(), String> {
        let render_res = self.render_and_present();
        if let Err(media_err) = self.dispatch_media(action) {
            if !matches!(action, MediaAction::Stop) {
                (self.screen, self.playback, self.volume, self.muted) = snap;
                let _ = self.render_and_present();
            }
            return Err(media_err);
        }
        render_res
    }

    fn current_item_count(&self) -> usize {
        self.current_content().items.len()
    }

    fn max_focus_index(&self) -> usize {
        let count = self.current_item_count();
        if count > 0 { count - 1 } else { MAX_FOCUS_INDEX }
    }

    fn apply_key(&mut self, key: &str) -> Option<MediaAction> {
        Some(match key {
            "Up" | "Left" => { self.focus_index = self.focus_index.saturating_sub(1); MediaAction::None }
            "Down" | "Right" => {
                let max_idx = self.max_focus_index();
                self.focus_index = (self.focus_index + 1).min(max_idx);
                MediaAction::None
            }
            "Select" => match self.screen {
                TvScreen::Home if self.current_item_count() > 0 => {
                    self.screen = TvScreen::Player;
                    self.start_playback()
                }
                TvScreen::Home => {
                    self.screen = match self.focus_index {
                        0 => TvScreen::Catalog,
                        1 => TvScreen::Search,
                        2 => TvScreen::Settings,
                        _ => TvScreen::Player,
                    };
                    self.focus_index = 0;
                    MediaAction::None
                }
                TvScreen::Catalog | TvScreen::Search | TvScreen::Channels | TvScreen::Movies | TvScreen::Detail => {
                    self.screen = TvScreen::Player;
                    self.start_playback()
                }
                TvScreen::Settings => MediaAction::None,
                TvScreen::Player | TvScreen::PlayerOsd => self.toggle_play_pause(),
            },
            "Back" => {
                let in_player = matches!(self.screen, TvScreen::Player | TvScreen::PlayerOsd);
                self.focus_index = 0;
                if in_player { self.exit_to_home() } else { self.screen = TvScreen::Home; MediaAction::None }
            }
            "Home" | "home" => self.exit_to_home(),
            "Channels" | "channels" => self.switch_screen_stopping_playback(TvScreen::Channels),
            "Movies" | "movies" => self.switch_screen_stopping_playback(TvScreen::Movies),
            "Catalog" | "catalog" => self.switch_screen_stopping_playback(TvScreen::Catalog),
            "Search" | "search" => self.switch_screen_stopping_playback(TvScreen::Search),
            "Settings" | "settings" => self.switch_screen_stopping_playback(TvScreen::Settings),
            "Play" => { self.screen = TvScreen::Player; self.start_playback() }
            "Pause" => if self.playback == "playing" { self.playback = "paused"; MediaAction::SetPaused(true) } else { MediaAction::None },
            "PlayPause" => { if self.playback == "stopped" { self.screen = TvScreen::Player; } self.toggle_play_pause() }
            "Stop" => self.exit_to_home(),
            "VolUp" | "VolumeUp" => self.apply_set_volume(self.volume.saturating_add(5).min(100)),
            "VolDown" | "VolumeDown" => { self.volume = self.volume.saturating_sub(5); MediaAction::SetVolume(self.volume, false) }
            "Mute" => { self.muted = !self.muted; MediaAction::SetMuted(self.muted) }
            _ => return None,
        })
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
    hw_stop: Arc<AtomicBool>,
    hw_thread: Option<JoinHandle<()>>,
    fb_summary: String,
    _catalog: Arc<SqliteCatalogStore>,
    _userstate: SqliteUserStateStore,
}

impl LiveRuntime {
    /// Ensures `data_dir` exists, renders the initial `TvScreen::Home` frame,
    /// and starts the HTTP/WebSocket remote server on `bind_addr`.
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

    /// Starts [`LiveRuntime`] with injected media, CEC, evdev, and present-hook backends.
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

        let mut initial_state = LiveState::new(fb_scanout, Arc::clone(&catalog), media);
        initial_state
            .render_and_present()
            .map_err(|reason| AppError::Backend {
                target: "live",
                reason,
            })?;
        initial_state.on_present = on_present;

        let state = Arc::new(Mutex::new(initial_state));
        let handler_state = Arc::clone(&state);
        let on_message: Arc<dyn Fn(&str) -> Vec<String> + Send + Sync> = Arc::new(move |raw| {
            let cmd = match extract_ws_command(raw) {
                Ok(cmd) => cmd,
                Err(msg) => return vec![error_json(msg)],
            };
            let mut guard = handler_state.lock().unwrap_or_else(|e| e.into_inner());
            let snap = guard.snapshot();
            let (last_key, action) = match cmd {
                WsCommand::Key(key) => {
                    let Some(action) = guard.apply_key(key) else {
                        return vec![r#"{"type":"error","message":"unknown key command"}"#.to_owned()];
                    };
                    (key, action)
                }
                WsCommand::SetVolume(level) => ("SetVolume", guard.apply_set_volume(level)),
            };
            if let Err(err) = guard.present_and_dispatch(snap, action) {
                return vec![error_json(&err)];
            }
            vec![guard.state_json(last_key)]
        });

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

        let hw_stop = Arc::new(AtomicBool::new(false));
        let hw_thread = spawn_hw_input_thread(Arc::clone(&hw_stop), Arc::clone(&state), cec, evdev);
        Ok(Self {
            server,
            state,
            hw_stop,
            hw_thread: Some(hw_thread),
            fb_summary,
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

    /// Stops the HTTP/WebSocket server cleanly.
    pub fn shutdown(mut self) {
        self.hw_stop.store(true, Ordering::Release);
        if let Some(handle) = self.hw_thread.take() {
            let _ = handle.join();
        }
        self.server.shutdown();
    }
}

fn spawn_hw_input_thread(
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<LiveState>>,
    cec: Arc<dyn CecInputPort>,
    evdev: Arc<dyn EvdevInputPort>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("zephyr-hw-input".to_owned())
        .spawn(move || {
            let mut cec_enabled = true;
            while !stop.load(Ordering::Acquire) {
                let mut active = false;
                if cec_enabled {
                    match cec.poll_key() {
                        Ok(Some(key)) => {
                            dispatch_hw_key(&state, key);
                            active = true;
                        }
                        Ok(None) => {}
                        Err(CecError::Unavailable { .. }) => cec_enabled = false,
                        Err(_) => {}
                    }
                }
                if let Some(key) = evdev.next_key() {
                    dispatch_hw_key(&state, key);
                    active = true;
                }
                if !active {
                    thread::sleep(Duration::from_millis(5));
                }
            }
        })
        .expect("spawn zephyr-hw-input thread")
}

fn dispatch_hw_key(state: &Mutex<LiveState>, key: KeyCode) {
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    let snap = guard.snapshot();
    let Some(action) = guard.apply_key(key_code_name(key)) else { return; };
    if let Err(err) = guard.present_and_dispatch(snap, action) {
        eprintln!("zephyr hw input error ({key:?}): {err}");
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
}

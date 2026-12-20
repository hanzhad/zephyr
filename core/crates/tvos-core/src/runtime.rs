use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::sync::{Semaphore, broadcast, mpsc};
use tokio::task::JoinHandle as TokioJoinHandle;
use tvos_arbiter::display::{
    DisplayOsError, DisplayOsExecutor, LinuxDisplayOsExecutor, RecordingOsExecutor,
};
use tvos_arbiter::{
    AudioSwitchBackend, CecController, CecKeyDecoder, DisplayState, DisplayStateMachine,
    EvdevKeyReader, InboundKeyAction, InboundKeyEvent, InputArbiter, LinuxCecController,
    MockAudioBackend, MockCecController, MockNetworkController, NetworkController,
    PipeWireController, PipeWireError, SystemNetworkController, TransitionAction,
    WpctlAudioBackend, init_pipewire,
};
use tvos_cast::{CastManagerConfig, CastReceiverManager};
use tvos_player::playback_core::StreamResolver;
use tvos_player::{
    DvrPlayerController, HeadlessPlaneBackend, MpvConfig, ResolvedStream, StreamCandidate,
    StreamProtocol,
};
use tvos_plugins::{
    HandoffRequest, NormalizedCastHandoff, PluginFactBatch, PluginQuery, QuickJsPluginSandbox,
    QuickJsSandboxConfig, WasmPluginSandbox, WasmSandboxConfig, WebVideoCasterHandoff,
};
use tvos_protocol::{
    AbrCap, AudioOutput, CastBridge, CastControlAction, CastOwner, CastReceiverKind,
    CastStateSnapshot, CecControlAction, CecPowerState, ChannelSummary, ClientCommand,
    CommandErrorCode, CoreEvent, DisplayArbitrator, EpgProgram, LocaleCode, MediaRef,
    MediaRefKind, MockFaultKind, NavigationKey, OnboardingFlow, PlaybackMode, PlayerControlError,
    PlayerController, PlayerSnapshot, PreviewFrame, QuickResumeCapsule, SourceApp,
    SystemStateSnapshot, TouchDeltaFrame, TvOsHostEvent, WebAppName, YtHasChannel,
    contains_secret_pattern, guard_no_secrets,
};
use tvos_server::{BoxFuture, CoreBackend, HealthSnapshot};
use tvos_app_miracast::MiracastService;
use tvos_app_onboarding::{
    AuthCredentialSink, AuthTokenPair, FixtureSweetTvAuthClient, FixtureYouTubeAuthClient,
    OnboardingActionInput, OnboardingService, PollResult, ServiceError as OnboardingError,
    YouTubeApiCredentials as YtCreds, service_slug, validate_youtube_key_inputs,
};
use tvos_app_sweettv::live_client::sweettv_stream_headers;
use tvos_app_sweettv::{
    ARCHIVE_EPG_FRESH_TTL_SECS, CatalogCacheLookup, LIVE_EPG_FRESH_TTL_SECS, LiveSweetHttpClient,
    MockSweetClient, SWEETTV_IMAGE_HOSTS, ServiceError as SweetServiceError, SweetHttpClient,
    SweetStore, SweetTvService, VodDetailCacheLookup, day_key_from_ts,
    strip_cloudflare_image_proxy, strip_programme_prefix, sweettv_channel_tabs,
};
use tvos_app_youtube::stream_extractor::{
    InnertubePlayerHttp, ResolvedYouTubeStream, StreamExtractError, StreamPreferences,
    extract_stream,
};
use tvos_app_youtube::{
    LiveYouTubeClient, MockYouTubeClient, YouTubeAccountContext, YouTubeApiClient,
    YouTubeCacheLookup, YouTubeService,
};
use tvos_store::{
    ApiCredentials, MAX_RAM_BUDGET_BYTES, MIN_RAM_BUDGET_BYTES, QuickResumeStore, RamStore,
    RamStoreConfig, ServiceTokens, StateStore, TokenStore,
};

use crate::scene_actor::SceneActorHandle;
use crate::seed::{SeedDataset, build_seed_dataset, populate_ram_store};

pub enum RuntimeAudioBackend {
    Mock(MockAudioBackend),
    Wpctl(WpctlAudioBackend),
}

impl RuntimeAudioBackend {
    pub fn for_mode(headless: bool) -> Self {
        if headless {
            Self::Mock(MockAudioBackend::with_pi_sinks())
        } else {
            Self::Wpctl(WpctlAudioBackend)
        }
    }

    pub const fn is_mock(&self) -> bool {
        matches!(self, Self::Mock(_))
    }

    pub const fn is_wpctl(&self) -> bool {
        matches!(self, Self::Wpctl(_))
    }
}

impl AudioSwitchBackend for RuntimeAudioBackend {
    fn wpctl_status(&self) -> Result<String, PipeWireError> {
        match self {
            Self::Mock(b) => b.wpctl_status(),
            Self::Wpctl(b) => b.wpctl_status(),
        }
    }

    fn run_command(&self, args: &[String]) -> Result<(), PipeWireError> {
        match self {
            Self::Mock(b) => b.run_command(args),
            Self::Wpctl(b) => b.run_command(args),
        }
    }
}

pub enum RuntimeDisplayOsExecutor {
    Recording(RecordingOsExecutor),
    Linux(LinuxDisplayOsExecutor),
}

impl RuntimeDisplayOsExecutor {
    pub fn for_mode(headless: bool, drm_device: Option<PathBuf>, drm_fd: Option<i32>) -> Self {
        if headless {
            Self::Recording(RecordingOsExecutor::new())
        } else {
            let mut exec = LinuxDisplayOsExecutor::new();
            if let Some(dev) = drm_device {
                exec = exec.with_drm_device(dev);
            }
            if let Some(fd) = drm_fd {
                exec = exec.with_drm_fd(fd);
            }
            Self::Linux(exec)
        }
    }

    pub fn for_mode_with_live_drm_fd(
        headless: bool,
        drm_device: Option<PathBuf>,
        drm_fd_cell: Arc<AtomicI32>,
    ) -> Self {
        if headless {
            Self::Recording(RecordingOsExecutor::new())
        } else {
            let mut exec = LinuxDisplayOsExecutor::new();
            if let Some(dev) = drm_device {
                exec = exec.with_drm_device(dev);
            }
            if drm_fd_cell.load(Ordering::SeqCst) >= 0 {
                exec = exec.with_drm_master_hook(move |acquire| {
                    let fd = drm_fd_cell.load(Ordering::SeqCst);
                    if fd < 0 {
                        return Err(DisplayOsError::DrmMaster(
                            "scene actor DRM fd is closed".to_owned(),
                        ));
                    }
                    let action = if acquire {
                        TransitionAction::AcquireDrmMaster
                    } else {
                        TransitionAction::ReleaseDrmMaster
                    };
                    LinuxDisplayOsExecutor::new()
                        .with_drm_fd(fd)
                        .execute(&action)
                });
            }
            Self::Linux(exec)
        }
    }

    pub const fn is_recording(&self) -> bool {
        matches!(self, Self::Recording(_))
    }

    pub const fn is_linux(&self) -> bool {
        matches!(self, Self::Linux(_))
    }

    pub fn recorded_actions(&self) -> Vec<TransitionAction> {
        match self {
            Self::Recording(r) => r.actions(),
            Self::Linux(_) => Vec::new(),
        }
    }

    pub fn recording_executor(&self) -> Option<&RecordingOsExecutor> {
        match self {
            Self::Recording(r) => Some(r),
            Self::Linux(_) => None,
        }
    }
}

impl DisplayOsExecutor for RuntimeDisplayOsExecutor {
    fn execute(&self, action: &TransitionAction) -> Result<(), DisplayOsError> {
        match self {
            Self::Recording(r) => r.execute(action),
            Self::Linux(l) => l.execute(action),
        }
    }
}

pub enum YouTubeStreamBackend {
    Live(Arc<LiveYouTubeClient>),
    Http(Arc<dyn InnertubePlayerHttp>),
}

impl YouTubeStreamBackend {
    pub fn resolve_stream(
        &self,
        video_id: &str,
        prefs: StreamPreferences,
    ) -> Result<ResolvedYouTubeStream, StreamExtractError> {
        match self {
            Self::Live(client) => client.resolve_stream(video_id, prefs),
            Self::Http(http) => extract_stream(http.as_ref(), video_id, prefs),
        }
    }
}

pub struct CoreStreamResolver {
    sweettv: Arc<SweetTvService<Arc<dyn SweetHttpClient>>>,
    youtube: Option<YouTubeStreamBackend>,
    locale: LocaleCode,
}

impl CoreStreamResolver {
    pub fn new(
        sweettv: Arc<SweetTvService<Arc<dyn SweetHttpClient>>>,
        youtube: Option<YouTubeStreamBackend>,
        locale: LocaleCode,
    ) -> Self {
        Self {
            sweettv,
            youtube,
            locale,
        }
    }
}

impl StreamResolver for CoreStreamResolver {
    fn resolve_channel_stream(
        &self,
        ch_id: &str,
        prog_id: Option<&str>,
        excl: &[String],
    ) -> Result<ResolvedStream, PlayerControlError> {
        let raw_ch = ch_id.strip_prefix("ch:").unwrap_or(ch_id);
        let channel_num = raw_ch.parse::<i64>().map_err(|_| PlayerControlError {
            code: CommandErrorCode::StreamUnavailable,
            message: format!("non-numeric channel id: {ch_id}"),
        })?;
        let prog_num = prog_id.and_then(|s| s.parse::<i64>().ok());
        let excl_refs: Vec<&str> = excl.iter().map(String::as_str).collect();
        self.sweettv
            .open_tv_stream(channel_num, prog_num, &excl_refs, self.locale)
            .map_err(|e| PlayerControlError {
                code: CommandErrorCode::StreamUnavailable,
                message: e.to_string(),
            })
    }

    fn resolve_vod_stream(
        &self,
        cid: &str,
        ep_id: Option<&str>,
        cap: AbrCap,
        excl: &[String],
    ) -> Result<ResolvedStream, PlayerControlError> {
        let numeric_vod = cid.strip_prefix("vod:").unwrap_or(cid).parse::<i64>().ok();
        if cid.starts_with("yt:") || numeric_vod.is_none() {
            let video_id = cid.strip_prefix("yt:").unwrap_or(cid);
            let yt = self.youtube.as_ref().ok_or_else(|| PlayerControlError {
                code: CommandErrorCode::StreamUnavailable,
                message: "YouTube stream resolver not configured".to_owned(),
            })?;
            let prefs = StreamPreferences {
                max_height: match cap {
                    AbrCap::P720 => 720,
                    _ => 1080,
                },
                prefer_h264: true,
            };
            let resolved = yt.resolve_stream(video_id, prefs).map_err(|e| PlayerControlError {
                code: CommandErrorCode::StreamUnavailable,
                message: e.to_string(),
            })?;
            let host = resolved
                .video_url
                .split("://")
                .nth(1)
                .and_then(|s| s.split('/').next())
                .unwrap_or("googlevideo.com")
                .to_owned();
            return Ok(ResolvedStream {
                stream_url: resolved.video_url.clone(),
                host: host.clone(),
                protocol: StreamProtocol::Hls,
                drm_widevine: false,
                license_url: None,
                thumbnails_playlist_url: None,
                thumbnails: None,
                candidates: vec![StreamCandidate {
                    host,
                    url: resolved.video_url,
                }],
            });
        }
        let movie_id = numeric_vod.expect("checked above");
        let ep_num = ep_id.and_then(|s| s.parse::<i64>().ok());
        let owner_id = self
            .sweettv
            .sweet_store()
            .get_title_detail(cid)
            .ok()
            .flatten()
            .and_then(|v| v.get("owner_id").and_then(serde_json::Value::as_i64))
            .unwrap_or(0);
        let excl_refs: Vec<&str> = excl.iter().map(String::as_str).collect();
        self.sweettv
            .resolve_vod_stream(movie_id, ep_num, owner_id, cap, &excl_refs, self.locale)
            .map_err(|e| PlayerControlError {
                code: CommandErrorCode::StreamUnavailable,
                message: e.to_string(),
            })
    }
}

/// Maps an inbound `evdev` or HDMI-CEC key event into a `ClientCommand::KeyInput`.
pub fn inbound_key_to_command(event: InboundKeyEvent) -> Option<ClientCommand> {
    if event.action == InboundKeyAction::Release {
        return None;
    }
    event.key.to_navigation_key().map(|key| ClientCommand::KeyInput {
        key,
        repeat: event.action == InboundKeyAction::Repeat,
    })
}

#[derive(Debug, Clone)]
pub struct CoreConfig {
    pub headless: bool,
    pub drm_device: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub ram_cap_mb: usize,
    pub tv_shell_path: Option<PathBuf>,
    pub sweettv_live: bool,
    pub sweettv_settings: Option<PathBuf>,
    pub youtube_live: bool,
    pub idle_standby_secs: u64,
}

impl Default for CoreConfig {
    fn default() -> Self {
        Self {
            headless: true,
            drm_device: None,
            data_dir: None,
            ram_cap_mb: 45,
            tv_shell_path: None,
            sweettv_live: false,
            sweettv_settings: None,
            youtube_live: false,
            idle_standby_secs: crate::cli::DEFAULT_IDLE_STANDBY_SECS,
        }
    }
}

#[derive(Debug, Default)]
struct MockFaultState {
    next_command_error: Option<CommandErrorCode>,
    latency_ms: u64,
}

struct CoreMutableState {
    system: SystemStateSnapshot,
    channels: Vec<ChannelSummary>,
    epg_by_channel: std::collections::HashMap<String, Vec<EpgProgram>>,
    epg_fetched_at_ms: i64,
    mock_fault: MockFaultState,
    active_cast_kind: Option<CastReceiverKind>,
    sweettv_device_token: Option<String>,
    youtube_device_code: Option<String>,
}

/// Unified event emitter delivering every `CoreEvent` to both WebSocket subscribers and `SceneActor`.
#[derive(Clone)]
struct EventBus {
    scene_actor: SceneActorHandle,
    events_tx: broadcast::Sender<CoreEvent>,
    server_time_ms: Arc<AtomicI64>,
}

impl EventBus {
    fn monotonic_now_ms(&self) -> i64 {
        let wall = current_unix_ms();
        let mut cur = self.server_time_ms.load(Ordering::SeqCst);
        loop {
            let next = wall.max(cur);
            match self.server_time_ms.compare_exchange(
                cur,
                next,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return next,
                Err(actual) => cur = actual,
            }
        }
    }

    fn emit(&self, event: CoreEvent) {
        let now_ms = self.monotonic_now_ms();
        self.scene_actor
            .dispatch_event(TvOsHostEvent::from(event.clone()), now_ms);
        let _ = self.events_tx.send(event);
    }
}

pub struct PluginSandboxes {
    pub quickjs_config: QuickJsSandboxConfig,
    pub wasm: WasmPluginSandbox,
}

pub struct CoreRuntime {
    ram_store: Arc<RamStore>,
    ephemeral_ram_dir: Option<PathBuf>,
    state_store: Arc<StateStore>,
    quick_resume: Arc<QuickResumeStore>,
    sweet_store: Arc<SweetStore>,
    player: Arc<DvrPlayerController>,
    cast_manager: Arc<CastReceiverManager>,
    arbitrator: Arc<DisplayStateMachine>,
    display_executor: RuntimeDisplayOsExecutor,
    miracast_service: Arc<MiracastService>,
    pipewire: Mutex<PipeWireController<RuntimeAudioBackend>>,
    input_arbiter: Arc<InputArbiter>,
    cec: Arc<dyn CecController>,
    network: Arc<dyn NetworkController>,
    sweettv_live: bool,
    headless: bool,
    sweettv: Arc<SweetTvService<Arc<dyn SweetHttpClient>>>,
    youtube: Arc<YouTubeService<Arc<dyn YouTubeApiClient>>>,
    onboarding: Arc<OnboardingService>,
    token_store: Option<TokenStore>,
    sweettv_auth: FixtureSweetTvAuthClient,
    youtube_auth: FixtureYouTubeAuthClient,
    plugins: Mutex<PluginSandboxes>,
    scene_actor: SceneActorHandle,
    scene_thread: Mutex<Option<JoinHandle<()>>>,
    js_cmd_task: Mutex<Option<TokioJoinHandle<()>>>,
    input_task: Mutex<Option<TokioJoinHandle<()>>>,
    purge_task: Mutex<Option<TokioJoinHandle<()>>>,
    idle_standby_task: Mutex<Option<TokioJoinHandle<()>>>,
    events_tx: broadcast::Sender<CoreEvent>,
    mutable: Arc<Mutex<CoreMutableState>>,
    bg_semaphore: Arc<Semaphore>,
    last_ack_tx_id: Arc<AtomicU64>,
    server_time_ms: Arc<AtomicI64>,
    last_activity_ms: Arc<AtomicI64>,
    idle_standby_ms: i64,
    boot_instant: Instant,
}

impl CoreRuntime {
    pub async fn new(config: CoreConfig) -> Result<Arc<Self>, String> {
        Self::new_with_clients(config, None, None).await
    }

    pub async fn new_with_clients(
        config: CoreConfig,
        sweet_override: Option<Arc<dyn SweetHttpClient>>,
        yt_override: Option<Arc<dyn YouTubeApiClient>>,
    ) -> Result<Arc<Self>, String> {
        let now_ms = current_unix_ms();

        let (ram_dir, ephemeral_ram_dir) = match &config.data_dir {
            Some(dir) => (dir.join("ram"), None),
            None => {
                let uniq = format!(
                    "tvos-core-ram-{}-{}",
                    std::process::id(),
                    now_ms
                );
                let p = std::env::temp_dir().join(uniq);
                (p.clone(), Some(p))
            }
        };

        let budget_bytes = config.ram_cap_mb.saturating_mul(1024 * 1024);
        let ram_cfg = if (MIN_RAM_BUDGET_BYTES..=MAX_RAM_BUDGET_BYTES).contains(&budget_bytes) {
            RamStoreConfig::new(&ram_dir, budget_bytes)
        } else {
            let safe_total = budget_bytes.max(1024 * 1024);
            RamStoreConfig::for_testing(&ram_dir, safe_total, safe_total / 2)
        }
        .map_err(|e| format!("RamStoreConfig: {e}"))?;

        let ram_store = Arc::new(RamStore::new(ram_cfg).map_err(|e| format!("RamStore: {e}"))?);

        let (state_store, quick_resume, sweet_store) = match &config.data_dir {
            Some(dir) => {
                std::fs::create_dir_all(dir).map_err(|e| format!("create data_dir: {e}"))?;
                let st = StateStore::open(dir.join("state.db"))
                    .map_err(|e| format!("StateStore::open: {e}"))?;
                let qr = QuickResumeStore::open(dir.join("quick_resume.db"))
                    .map_err(|e| format!("QuickResumeStore::open: {e}"))?;
                let sw = SweetStore::open(dir.join("sweettv.db"))
                    .map_err(|e| format!("SweetStore::open: {e}"))?;
                (Arc::new(st), Arc::new(qr), Arc::new(sw))
            }
            None => {
                let st = StateStore::open_in_memory()
                    .map_err(|e| format!("StateStore::open_in_memory: {e}"))?;
                let qr = QuickResumeStore::open_in_memory()
                    .map_err(|e| format!("QuickResumeStore::open_in_memory: {e}"))?;
                let sw = SweetStore::open_in_memory()
                    .map_err(|e| format!("SweetStore::open_in_memory: {e}"))?;
                (Arc::new(st), Arc::new(qr), Arc::new(sw))
            }
        };

        let mut dataset: SeedDataset = build_seed_dataset(now_ms);
        let sweettv_live = config.sweettv_live || config.sweettv_settings.is_some();

        // Tier 0 (Boot Instant): purge expired records locally and hydrate from SweetStore
        // without blocking startup on live upstream HTTP requests.
        let _ = sweet_store.purge_expired(now_ms / 1000, 7);

        let mut live_sync_client: Option<Arc<LiveSweetHttpClient>> = None;
        let sweet_client: Arc<dyn SweetHttpClient> = match sweet_override {
            Some(custom) => custom,
            None if sweettv_live => {
                let live = Arc::new(LiveSweetHttpClient::new(config.sweettv_settings.clone()));
                live_sync_client = Some(Arc::clone(&live));
                live
            }
            None => Arc::new(MockSweetClient::with_default_fixtures()),
        };

        if sweettv_live
            && let Ok(live_channels) = sweet_store.get_channel_summaries()
            && !live_channels.is_empty()
        {
            dataset.channels = live_channels;
            let from_ms = now_ms - 7 * 86_400_000;
            let to_ms = now_ms + 3 * 86_400_000;
            if let Ok(live_epg) = sweet_store.load_epg_window(from_ms, to_ms, LocaleCode::Ru) {
                let mut grouped: HashMap<String, Vec<EpgProgram>> = HashMap::new();
                for ch in &dataset.channels {
                    grouped.entry(ch.id.clone()).or_default();
                }
                for prog in &live_epg {
                    grouped
                        .entry(prog.channel_id.clone())
                        .or_default()
                        .push(prog.clone());
                }
                for list in grouped.values_mut() {
                    list.sort_by(|a, b| a.start_ms.cmp(&b.start_ms).then_with(|| a.id.cmp(&b.id)));
                }
                dataset.epg_programs = live_epg;
                dataset.epg_by_channel = grouped;
            }
        }

        populate_ram_store(&ram_store, &dataset);

        let player = Arc::new(
            if config.headless {
                DvrPlayerController::new_headless(now_ms)
            } else {
                DvrPlayerController::new(
                    MpvConfig::drm(),
                    Arc::new(HeadlessPlaneBackend::new()),
                    now_ms,
                )
            }
            .map_err(|e| format!("DvrPlayerController: {e}"))?,
        );
        player.register_channels(dataset.channels.clone());
        player.register_epg(dataset.epg_programs.clone());
        for item in &dataset.contents {
            player.register_content(item.clone());
        }

        let cast_manager = Arc::new(CastReceiverManager::new(CastManagerConfig::default()));
        let arbitrator = Arc::new(DisplayStateMachine::new());
        let miracast_service = Arc::new(MiracastService::with_state_machine(
            Arc::clone(&arbitrator),
            Some(Arc::clone(&cast_manager)),
            19000,
        ));

        let _ = init_pipewire();
        let pipewire = Mutex::new(PipeWireController::new(RuntimeAudioBackend::for_mode(
            config.headless,
        )));
        let input_arbiter = Arc::new(InputArbiter::new());

        let cec: Arc<dyn CecController> = if config.headless {
            Arc::new(MockCecController::new(CecPowerState::On))
        } else {
            Arc::new(LinuxCecController::default())
        };
        let network: Arc<dyn NetworkController> = if config.headless {
            Arc::new(MockNetworkController::default())
        } else {
            Arc::new(SystemNetworkController::default())
        };

        let net_status = network.status();
        let cec_state = cec.power_state();

        let sweettv = Arc::new(SweetTvService::with_state_store(
            sweet_client,
            Arc::clone(&sweet_store),
            Arc::clone(&state_store),
        ));
        let (yt_client, live_yt_stream): (Arc<dyn YouTubeApiClient>, Option<YouTubeStreamBackend>) =
            match yt_override {
                Some(custom) => (custom, None),
                None if config.youtube_live || !config.headless => {
                    let live = Arc::new(LiveYouTubeClient::new());
                    (
                        Arc::clone(&live) as Arc<dyn YouTubeApiClient>,
                        Some(YouTubeStreamBackend::Live(live)),
                    )
                }
                None => (Arc::new(MockYouTubeClient::from_default_fixture()), None),
            };
        let youtube = Arc::new(YouTubeService::new(yt_client));
        let onboarding = Arc::new(OnboardingService::new(
            config.data_dir.as_ref().map(|d| d.join("onboarding")),
        ));
        let token_store = config.data_dir.as_ref().map(|d| TokenStore::new(d.join("tokens.json")));
        let (sweettv_auth, youtube_auth) = (FixtureSweetTvAuthClient::default_fixture(), FixtureYouTubeAuthClient::default_fixture());
        let mut stored_tokens = token_store.as_ref().and_then(|s| s.load().ok()).unwrap_or_default();
        if !config.headless {
            refresh_expired_tokens(&onboarding, token_store.as_ref(), &stored_tokens, &sweettv_auth, &youtube_auth, now_ms);
            if let Some(ref s) = token_store { stored_tokens = s.load().unwrap_or(stored_tokens); }
        }

        let quickjs_config = QuickJsSandboxConfig::default();
        let wasm_plugin = WasmPluginSandbox::new(WasmSandboxConfig::default())
            .map_err(|e| format!("WasmPluginSandbox: {e}"))?;
        let plugins = Mutex::new(PluginSandboxes {
            quickjs_config,
            wasm: wasm_plugin,
        });

        let (js_cmd_tx, mut js_cmd_rx) = mpsc::unbounded_channel::<ClientCommand>();
        let image_provider: Arc<dyn tvos_protocol::ImageProvider> =
            Arc::clone(&ram_store) as Arc<dyn tvos_protocol::ImageProvider>;
        let (scene_actor, scene_thread) =
            SceneActorHandle::spawn_with_drm(image_provider, js_cmd_tx, config.drm_device.clone())
                .map_err(|e| format!("SceneActor: {e}"))?;
        let display_executor = RuntimeDisplayOsExecutor::for_mode_with_live_drm_fd(
            config.headless,
            config.drm_device.clone(),
            scene_actor.drm_fd_cell(),
        );

        let (events_tx, _) = broadcast::channel(512);

        let favourites: Vec<String> = dataset
            .channels
            .iter()
            .filter(|c| c.favourite == Some(true))
            .map(|c| format!("ch:{}", c.id))
            .collect();

        let resume_positions = state_store.resume_positions_map().unwrap_or_default();

        let (yt_keys_configured, yt_signed_in, sweettv_signed_in) = if config.headless {
            (true, true, true)
        } else {
            (
                stored_tokens.has_credentials("youtube") || onboarding.yt_keys_configured(),
                stored_tokens.is_signed_in("youtube"),
                stored_tokens.is_signed_in("sweettv"),
            )
        };

        let system = SystemStateSnapshot {
            lang: LocaleCode::Ru,
            audio_out: AudioOutput::Hdmi,
            cec_state,
            quality_cap: AbrCap::P1080,
            favourites,
            resume_positions,
            yt_keys_configured,
            yt_signed_in,
            yt_profiles: None,
            active_yt_profile_id: None,
            yt_has_channel: Some(YtHasChannel::Yes),
            sweettv_signed_in,
            device_ip: net_status.device_ip,
            network_kind: net_status.network_kind,
        };

        let runtime = Arc::new(Self {
            ram_store,
            ephemeral_ram_dir,
            state_store,
            quick_resume,
            sweet_store,
            player,
            cast_manager,
            arbitrator,
            display_executor,
            miracast_service,
            pipewire,
            input_arbiter,
            cec,
            network,
            sweettv_live,
            headless: config.headless,
            sweettv,
            youtube,
            onboarding,
            token_store,
            sweettv_auth,
            youtube_auth,
            plugins,
            scene_actor,
            scene_thread: Mutex::new(Some(scene_thread)),
            js_cmd_task: Mutex::new(None),
            input_task: Mutex::new(None),
            purge_task: Mutex::new(None),
            idle_standby_task: Mutex::new(None),
            events_tx,
            mutable: Arc::new(Mutex::new(CoreMutableState {
                system,
                channels: dataset.channels,
                epg_by_channel: dataset.epg_by_channel,
                epg_fetched_at_ms: now_ms,
                mock_fault: MockFaultState::default(),
                active_cast_kind: None,
                sweettv_device_token: None,
                youtube_device_code: None,
            })),
            bg_semaphore: Arc::new(Semaphore::new(3)),
            last_ack_tx_id: Arc::new(AtomicU64::new(0)),
            server_time_ms: Arc::new(AtomicI64::new(now_ms)),
            last_activity_ms: Arc::new(AtomicI64::new(now_ms)),
            idle_standby_ms: i64::try_from(config.idle_standby_secs)
                .unwrap_or(i64::MAX / 1000)
                .saturating_mul(1000),
            boot_instant: Instant::now(),
        });

        // Wire AirPlay audio-only pause callback into tvos-player
        let rt_pause = Arc::downgrade(&runtime);
        runtime
            .cast_manager
            .set_audio_pause_callback(Arc::new(move || {
                if let Some(rt) = rt_pause.upgrade() {
                    let now = rt.monotonic_now_ms();
                    if rt.player.snapshot().mode != PlaybackMode::Idle
                        && let Ok(snap) = rt.player.set_paused(true, now)
                    {
                        let synced = rt.sync_player_snapshot(snap);
                        rt.emit_core_event(CoreEvent::PlayerState { player: synced });
                    }
                }
            }));

        // Spawn JS sendCommand -> CoreRuntime command router (never blocking KEY_INPUT on network)
        let rt_cmd = Arc::downgrade(&runtime);
        let js_task = tokio::spawn(async move {
            while let Some(cmd) = js_cmd_rx.recv().await {
                let Some(rt) = rt_cmd.upgrade() else {
                    break;
                };
                let is_async_network = matches!(
                    cmd,
                    ClientCommand::LoadCatalog { .. }
                        | ClientCommand::LoadVodDetail { .. }
                        | ClientCommand::SubscribeEpg { .. }
                );
                if is_async_network {
                    let rt_bg = Arc::clone(&rt);
                    tokio::spawn(async move {
                        let direct = rt_bg.handle_command(cmd).await;
                        for ev in direct {
                            let now_ms = rt_bg.monotonic_now_ms();
                            rt_bg.scene_actor.dispatch_event(TvOsHostEvent::from(ev), now_ms);
                        }
                    });
                } else {
                    let direct = rt.handle_command(cmd).await;
                    for ev in direct {
                        let now_ms = rt.monotonic_now_ms();
                        rt.scene_actor.dispatch_event(TvOsHostEvent::from(ev), now_ms);
                    }
                }
            }
        });
        *runtime.js_cmd_task.lock().expect("js_cmd_task lock") = Some(js_task);

        // Periodic 30-minute SQLite expiry purge
        let rt_purge = Arc::downgrade(&runtime);
        let purge_task = tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_secs(1800));
            iv.tick().await; // skip immediate tick (already ran in Tier 0)
            loop {
                iv.tick().await;
                let Some(rt) = rt_purge.upgrade() else {
                    break;
                };
                let store = Arc::clone(&rt.sweet_store);
                let now_s = rt.monotonic_now_ms() / 1000;
                let _ = tokio::task::spawn_blocking(move || store.purge_expired(now_s, 7)).await;
            }
        });
        *runtime.purge_task.lock().expect("purge_task lock") = Some(purge_task);

        // Periodic inactivity check for automatic TV + stick standby (default 30 min)
        if runtime.idle_standby_ms > 0 {
            let rt_idle = Arc::downgrade(&runtime);
            let idle_task = tokio::spawn(async move {
                let mut iv = tokio::time::interval(Duration::from_secs(30));
                iv.tick().await;
                loop {
                    iv.tick().await;
                    let Some(rt) = rt_idle.upgrade() else {
                        break;
                    };
                    let now = rt.monotonic_now_ms();
                    if rt.check_idle_standby(now) {
                        tracing::info!(
                            idle_standby_ms = rt.idle_standby_ms,
                            "entered auto-standby after inactivity timeout"
                        );
                    }
                }
            });
            *runtime
                .idle_standby_task
                .lock()
                .expect("idle_standby_task lock") = Some(idle_task);
        }

        if !config.headless {
            runtime.install_stream_resolver(live_yt_stream);
        }
        if runtime.scene_actor.drm_fd().is_some() {
            let player_ref = Arc::clone(&runtime.player);
            runtime
                .scene_actor
                .set_video_frame_hook(Some(Arc::new(move |fbo, w, h| {
                    if player_ref.is_media_loaded() {
                        tracing::trace!(fbo, w, h, "DRM video-frame composite hook invoked");
                    }
                })));
        }
        if !config.headless {
            let rt_input = Arc::downgrade(&runtime);
            let input_task = tokio::spawn(async move {
                spawn_inbound_input_listeners(rt_input).await;
            });
            *runtime.input_task.lock().expect("input_task lock") = Some(input_task);
        }

        // Load tv-shell.js into dedicated SceneActor if provided
        if let Some(ref bundle_path) = config.tv_shell_path {
            let init_events: Vec<TvOsHostEvent> = runtime
                .initial_connect_events()
                .into_iter()
                .map(TvOsHostEvent::from)
                .collect();
            runtime
                .scene_actor
                .load_bundle(bundle_path.clone(), now_ms, init_events)
                .await?;
        }

        // Tier 1 (Critical Live) + Tier 2 (Primary Catalogs) async warmup under bounded concurrency
        if sweettv_live {
            let rt_warm = Arc::downgrade(&runtime);
            let warmup_now_s = now_ms / 1000;
            let yt_live = config.youtube_live;
            tokio::spawn(async move {
                let Some(rt) = rt_warm.upgrade() else {
                    return;
                };
                // Tier 1: live channel sync (if LiveSweetHttpClient) + provider config
                if let Some(live) = live_sync_client {
                    let permit = rt.bg_semaphore.clone().acquire_owned().await.ok();
                    let sync_store = Arc::clone(&rt.sweet_store);
                    let sync_res = tokio::task::spawn_blocking(move || {
                        let _permit = permit;
                        live.sync_channels(&sync_store, warmup_now_s, LocaleCode::Ru)
                    })
                    .await;
                    if let Ok(Ok(synced)) = sync_res
                        && synced > 0
                    {
                        tracing::info!(channels = synced, "Tier 1 synced live channels");
                        if let Ok(live_channels) = rt.sweet_store.get_channel_summaries()
                            && !live_channels.is_empty()
                        {
                            let now_ms = rt.monotonic_now_ms();
                            let from_ms = now_ms - 7 * 86_400_000;
                            let to_ms = now_ms + 3 * 86_400_000;
                            let live_epg = rt
                                .sweet_store
                                .load_epg_window(from_ms, to_ms, LocaleCode::Ru)
                                .unwrap_or_default();
                            let mut grouped: HashMap<String, Vec<EpgProgram>> = HashMap::new();
                            for ch in &live_channels {
                                grouped.entry(ch.id.clone()).or_default();
                            }
                            for prog in &live_epg {
                                grouped
                                    .entry(prog.channel_id.clone())
                                    .or_default()
                                    .push(prog.clone());
                            }
                            for list in grouped.values_mut() {
                                list.sort_by(|a, b| {
                                    a.start_ms.cmp(&b.start_ms).then_with(|| a.id.cmp(&b.id))
                                });
                            }
                            rt.player.register_channels(live_channels.clone());
                            rt.player.register_epg(live_epg);
                            let _ = rt.ram_store.set_channels(live_channels.clone());
                            {
                                let mut guard = rt.mutable.lock().expect("mutable lock");
                                guard.channels = live_channels;
                                guard.epg_by_channel = grouped;
                                guard.epg_fetched_at_ms = now_ms;
                            }
                        }
                    }
                }

                // Warm config once (singleflight-coalesced)
                {
                    let permit = rt.bg_semaphore.clone().acquire_owned().await.ok();
                    let svc = Arc::clone(&rt.sweettv);
                    let _ = tokio::task::spawn_blocking(move || {
                        let _permit = permit;
                        let _ = svc.get_configuration(LocaleCode::Ru);
                    })
                    .await;
                }

                // Tier 2: primary sections under max 2 concurrent tasks
                let tier2_sem = Arc::new(Semaphore::new(2));
                let mut tier2_handles = Vec::new();
                for (section, filter) in [
                    ("channels", Some("main")),
                    ("movies", None),
                    ("series", None),
                    ("shows", None),
                ] {
                    let sem = Arc::clone(&tier2_sem);
                    let bg_sem = Arc::clone(&rt.bg_semaphore);
                    let svc = Arc::clone(&rt.sweettv);
                    tier2_handles.push(tokio::spawn(async move {
                        let _t2 = sem.acquire_owned().await.ok();
                        let _bg = bg_sem.acquire_owned().await.ok();
                        let _ = tokio::task::spawn_blocking(move || {
                            if let Err(err) = svc.load_catalog(
                                section,
                                filter,
                                None,
                                None,
                                0,
                                50,
                                AbrCap::P1080,
                                LocaleCode::Ru,
                                warmup_now_s,
                            ) {
                                tracing::debug!(error = %err, section, "sweettv Tier 2 warmup skipped");
                            } else {
                                tracing::info!(section, ?filter, "sweettv Tier 2 warmup ready");
                            }
                        })
                        .await;
                    }));
                }

                if yt_live {
                    let sem = Arc::clone(&tier2_sem);
                    let bg_sem = Arc::clone(&rt.bg_semaphore);
                    let yt_svc = Arc::clone(&rt.youtube);
                    tier2_handles.push(tokio::spawn(async move {
                        let _t2 = sem.acquire_owned().await.ok();
                        let _bg = bg_sem.acquire_owned().await.ok();
                        let _ = tokio::task::spawn_blocking(move || {
                            let _ = yt_svc.load_catalog_at(
                                "recommendations",
                                None,
                                None,
                                None,
                                None,
                                0,
                                50,
                                LocaleCode::Ru,
                                &YouTubeAccountContext::default(),
                                warmup_now_s,
                            );
                        })
                        .await;
                    }));
                }

                for h in tier2_handles {
                    let _ = h.await;
                }
            });
        }

        Ok(runtime)
    }

    pub fn sweettv_service(&self) -> &Arc<SweetTvService<Arc<dyn SweetHttpClient>>> {
        &self.sweettv
    }

    pub fn ram_store(&self) -> &Arc<RamStore> {
        &self.ram_store
    }

    pub fn state_store(&self) -> &Arc<StateStore> {
        &self.state_store
    }

    pub fn quick_resume_store(&self) -> &Arc<QuickResumeStore> {
        &self.quick_resume
    }

    pub fn sweet_store(&self) -> &Arc<SweetStore> {
        &self.sweet_store
    }

    pub fn player_controller(&self) -> &Arc<DvrPlayerController> {
        &self.player
    }

    pub fn cast_manager(&self) -> &Arc<CastReceiverManager> {
        &self.cast_manager
    }

    pub fn arbitrator(&self) -> &Arc<DisplayStateMachine> {
        &self.arbitrator
    }

    pub fn miracast_service(&self) -> &Arc<MiracastService> {
        &self.miracast_service
    }

    pub fn scene_actor(&self) -> &SceneActorHandle {
        &self.scene_actor
    }

    pub fn display_executor(&self) -> &RuntimeDisplayOsExecutor {
        &self.display_executor
    }

    pub fn install_stream_resolver(&self, youtube: Option<YouTubeStreamBackend>) {
        let lang = self.mutable.lock().expect("mutable lock").system.lang;
        let resolver = Arc::new(CoreStreamResolver::new(
            Arc::clone(&self.sweettv),
            youtube,
            lang,
        ));
        self.player.set_stream_resolver(resolver);
        self.player.set_stream_headers(sweettv_stream_headers());
    }

    pub fn dispatch_inbound_key(&self, event: InboundKeyEvent) -> Option<ClientCommand> {
        let cmd = inbound_key_to_command(event)?;
        let now_ms = self.monotonic_now_ms();
        let _ = self.execute_command_sync(cmd.clone(), now_ms);
        Some(cmd)
    }

    fn apply_display_os_transition(
        &self,
        from: &CastStateSnapshot,
        target: DisplayState,
        app: Option<WebAppName>,
    ) {
        let from_state = DisplayState::from_cast_owner(from.owner);
        let plan = match self
            .arbitrator
            .plan_from(from_state, from.app_name, target, app)
        {
            Ok(plan) => plan,
            Err(err) => {
                tracing::warn!(?from_state, ?target, error = %err, "DisplayStateMachine::plan_from failed");
                return;
            }
        };
        for (step, action) in plan.actions.iter().enumerate() {
            if let Err(err) = self.display_executor.execute(action) {
                tracing::warn!(
                    ?from_state,
                    ?target,
                    step,
                    ?action,
                    error = %err,
                    "DisplayOsExecutor::execute failed"
                );
                break;
            }
        }
    }

    pub fn network_status(&self) -> tvos_arbiter::NetworkStatus {
        self.network.status()
    }

    pub fn cast_snapshot(&self) -> CastStateSnapshot {
        self.arbitrator.current_state()
    }

    pub fn player_snapshot(&self) -> PlayerSnapshot {
        self.player.snapshot()
    }

    pub fn system_snapshot(&self) -> SystemStateSnapshot {
        self.system_state()
    }

    pub fn system_state(&self) -> SystemStateSnapshot {
        self.mutable.lock().expect("mutable lock").system.clone()
    }

    pub fn token_store(&self) -> Option<&TokenStore> { self.token_store.as_ref() }
    fn set_signed_in(&self, s: SourceApp, v: bool) {
        let sys = { let mut g = self.mutable.lock().expect("lock"); if s == SourceApp::Sweettv { g.system.sweettv_signed_in = v; } else { g.system.yt_signed_in = v; } g.system.clone() };
        if s == SourceApp::Sweettv { self.sweettv.invalidate_for_locale_change(); } else { self.youtube.invalidate_all(); }
        self.emit_core_event(CoreEvent::SystemState { system: sys });
    }
    pub fn save_service_tokens(&self, s: SourceApp, t: ServiceTokens) -> Result<(), String> {
        if let Some(ref st) = self.token_store { st.save_tokens(service_slug(s), t).map_err(|e| e.to_string())?; }
        self.set_signed_in(s, true); Ok(())
    }
    pub fn save_youtube_credentials(&self, c: YtCreds) -> Result<(), String> {
        let ev = self.onboarding.save_youtube_credentials(&c, &TokenStoreSink(self.token_store.as_ref()), self.monotonic_now_ms()).map_err(|e| e.to_string())?;
        let sys = { let mut g = self.mutable.lock().expect("lock"); g.system.yt_keys_configured = true; g.system.clone() };
        self.youtube.invalidate_all(); self.emit_core_event(ev); self.emit_core_event(CoreEvent::SystemState { system: sys }); Ok(())
    }
    pub fn sign_out(&self, s: SourceApp) -> Result<(), String> {
        let ev = self.onboarding.sign_out(s, &TokenStoreSink(self.token_store.as_ref()), self.monotonic_now_ms()).map_err(|e| e.to_string())?;
        self.emit_core_event(ev); self.set_signed_in(s, false); Ok(())
    }
    fn to_api_creds(c: &YtCreds) -> ApiCredentials { ApiCredentials { api_key: c.api_key.clone(), client_id: c.client_id.clone(), client_secret: c.client_secret.clone() } }
    fn load_yt_creds(&self) -> Option<YtCreds> {
        let c = self.token_store.as_ref()?.load().ok()?.credentials.get("youtube")?.clone();
        Some(YtCreds { api_key: c.api_key, client_id: c.client_id, client_secret: c.client_secret })
    }

    fn try_onboarding_special(&self, svc: SourceApp, flow: OnboardingFlow, action: tvos_protocol::OnboardingActionKind, creds: Option<tvos_protocol::OnboardingCredentials>, now: i64) -> Result<bool, String> {
        use tvos_protocol::OnboardingActionKind as Oak;
        let signed = { let g = self.mutable.lock().expect("lock"); if svc == SourceApp::Sweettv { g.system.sweettv_signed_in } else { g.system.yt_signed_in } };
        if action == Oak::SignOut || (flow == OnboardingFlow::Signin && action == Oak::Cancel && signed) { return self.sign_out(svc).map(|()| true); }
        if flow == OnboardingFlow::Keys && action == Oak::KeysValidated && let Some(c) = creds {
            let yt = YtCreds { api_key: c.api_key, client_id: c.client_id, client_secret: c.client_secret };
            if !self.headless || validate_youtube_key_inputs(&yt.api_key, &yt.client_id, &yt.client_secret).is_ok() { return self.save_youtube_credentials(yt).map(|()| true); }
            if let Some(ref s) = self.token_store { let _ = s.save_credentials("youtube", Self::to_api_creds(&yt)); }
        }
        if flow == OnboardingFlow::Signin && action == Oak::Start {
            let ok = match svc {
                SourceApp::Sweettv => self.onboarding.start_sweettv_signin(&self.sweettv_auth, now).map(|(_, t)| { self.mutable.lock().expect("lock").sweettv_device_token = Some(t); true }).map_err(|e| e.to_string())?,
                SourceApp::Youtube => self.load_yt_creds().map_or(Ok(false), |c| self.onboarding.start_youtube_signin(&self.youtube_auth, &c.client_id, now).map(|(_, d)| { self.mutable.lock().expect("lock").youtube_device_code = Some(d.device_code); true }).map_err(|e| e.to_string()))?,
            };
            if ok { self.emit_core_event(self.onboarding.onboarding_state_event(now)); return Ok(true); }
        }
        Ok(false)
    }

    fn finish_signin_done(&self, svc: SourceApp, now: i64) {
        let sink = TokenStoreSink(self.token_store.as_ref());
        let polled = match svc {
            SourceApp::Sweettv => self.mutable.lock().expect("lock").sweettv_device_token.take().is_some_and(|t| matches!(self.onboarding.poll_sweettv_signin(&self.sweettv_auth, &t, &sink, now), Ok(PollResult::Authorized(_)))),
            SourceApp::Youtube => self.mutable.lock().expect("lock").youtube_device_code.take().zip(self.load_yt_creds()).is_some_and(|(d, c)| matches!(self.onboarding.poll_youtube_signin(&self.youtube_auth, &c, &d, &sink, now), Ok(PollResult::Authorized(_)))),
        };
        if polled { self.set_signed_in(svc, true); } else {
            let s = service_slug(svc);
            let _ = self.save_service_tokens(svc, ServiceTokens { access_token: format!("{s}_s_{now}"), refresh_token: format!("{s}_r_{now}"), expires_at_ms: now + 3_600_000 });
        }
    }

    pub fn validate_cast_handoff(
        &self,
        req: &HandoffRequest,
    ) -> Result<NormalizedCastHandoff, tvos_plugins::PluginError> {
        WebVideoCasterHandoff::validate_and_normalize(req)
    }

    pub fn run_wasm_plugin(
        &self,
        module_bytes: &[u8],
        query: &PluginQuery,
    ) -> Result<(PluginFactBatch, u64), tvos_plugins::PluginError> {
        let guard = self.plugins.lock().expect("plugins lock");
        guard.wasm.execute_module(module_bytes, query)
    }

    pub fn run_quickjs_plugin(
        &self,
        script: &str,
        query: &PluginQuery,
    ) -> Result<PluginFactBatch, tvos_plugins::PluginError> {
        let cfg = self.plugins.lock().expect("plugins lock").quickjs_config;
        let mut sandbox = QuickJsPluginSandbox::new(cfg)?;
        sandbox.load_script(script)?;
        sandbox.execute_query(query)
    }

    /// Triggers a cast takeover (`AirPlay`, `Miracast`, `Moonlight`):
    /// pauses `tvos-player`, saves a `QuickResumeCapsule` in `tvos-store` (`<= 50 ms`),
    /// keeps `tvos-scene` UI overlays active, and broadcasts `CAST_STATE` + `PLAYER_STATE` + `QUICK_RESUME_LIST`.
    pub fn trigger_cast_takeover(
        &self,
        kind: CastReceiverKind,
        device_name: Option<&str>,
    ) -> Result<CastStateSnapshot, String> {
        let now_ms = self.monotonic_now_ms();
        let owner = match kind {
            CastReceiverKind::Airplay => CastOwner::Airplay,
            CastReceiverKind::Miracast | CastReceiverKind::Moonlight => CastOwner::Miracast,
        };
        let holder = match kind {
            CastReceiverKind::Airplay => "airplay",
            CastReceiverKind::Miracast => "miracast",
            CastReceiverKind::Moonlight => "moonlight",
        };

        // Stop any previous receiver if switching directly (e.g. simulator toggle)
        {
            let prev = self.mutable.lock().expect("mutable lock").active_cast_kind;
            if let Some(prev_kind) = prev
                && prev_kind != kind
            {
                let _ = self.cast_manager.stop_receiver(prev_kind);
                let prev_state = self.arbitrator.current_state();
                let _ = self.arbitrator.release_cast("", true);
                self.apply_display_os_transition(&prev_state, DisplayState::Shell, None);
            }
        }

        let mut cast_snap = self
            .cast_manager
            .start_receiver(kind)
            .map_err(|e| e.to_string())?;
        let prev_state = self.arbitrator.current_state();
        let arb_snap = match self
            .arbitrator
            .acquire_cast(owner, holder, device_name, None)
        {
            Ok(snap) => snap,
            Err(err) => {
                let _ = self.cast_manager.stop_receiver(kind);
                return Err(err.to_string());
            }
        };

        cast_snap.device_name = arb_snap.device_name.or(cast_snap.device_name);
        if kind == CastReceiverKind::Airplay && cast_snap.pin_code.is_none() {
            cast_snap.pin_code = Some("4829".to_owned());
        }
        cast_snap.since_ms = now_ms;
        self.mutable.lock().expect("mutable lock").active_cast_kind = Some(kind);
        self.apply_display_os_transition(&prev_state, DisplayState::from_cast_owner(owner), None);

        self.pause_and_save_quick_resume(now_ms);
        self.emit_core_event(CoreEvent::CastState {
            cast: cast_snap.clone(),
        });
        Ok(cast_snap)
    }

    /// Releases active cast ownership back to `CastOwner::Shell` in `0 ms` while `tvos-scene` stays warm.
    pub fn release_cast_to_shell(&self) -> CastStateSnapshot {
        let now_ms = self.monotonic_now_ms();
        let prev_kind = self
            .mutable
            .lock()
            .expect("mutable lock")
            .active_cast_kind
            .take();
        if let Some(kind) = prev_kind {
            let _ = self.cast_manager.stop_receiver(kind);
        }
        let prev_state = self.arbitrator.current_state();
        let mut snap = self
            .arbitrator
            .release_cast("shell", true)
            .unwrap_or(CastStateSnapshot {
                owner: CastOwner::Shell,
                device_name: None,
                pin_code: None,
                app_name: None,
                since_ms: now_ms,
            });
        snap.owner = CastOwner::Shell;
        snap.device_name = None;
        snap.pin_code = None;
        snap.app_name = None;
        snap.since_ms = now_ms;
        self.apply_display_os_transition(&prev_state, DisplayState::Shell, None);
        self.emit_core_event(CoreEvent::CastState { cast: snap.clone() });
        snap
    }

    pub async fn shutdown(&self) {
        let input_task = self.input_task.lock().expect("input_task lock").take();
        if let Some(task) = input_task {
            task.abort();
            let _ = task.await;
        }
        let idle_task = self
            .idle_standby_task
            .lock()
            .expect("idle_standby_task lock")
            .take();
        if let Some(task) = idle_task {
            task.abort();
            let _ = task.await;
        }
        let purge_task = self.purge_task.lock().expect("purge_task lock").take();
        if let Some(task) = purge_task {
            task.abort();
            let _ = task.await;
        }
        let js_task = self.js_cmd_task.lock().expect("js_cmd_task lock").take();
        if let Some(task) = js_task {
            task.abort();
            let _ = task.await;
        }
        self.scene_actor.shutdown().await;
        let scene_thread = self.scene_thread.lock().expect("scene_thread lock").take();
        if let Some(handle) = scene_thread {
            let _ = handle.join();
        }
        if let Some(ref dir) = self.ephemeral_ram_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    fn event_bus(&self) -> EventBus {
        EventBus {
            scene_actor: self.scene_actor.clone(),
            events_tx: self.events_tx.clone(),
            server_time_ms: Arc::clone(&self.server_time_ms),
        }
    }

    fn monotonic_now_ms(&self) -> i64 {
        let wall = current_unix_ms();
        let mut cur = self.server_time_ms.load(Ordering::SeqCst);
        loop {
            let next = wall.max(cur);
            match self.server_time_ms.compare_exchange(
                cur,
                next,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return next,
                Err(actual) => cur = actual,
            }
        }
    }

    fn record_ack_tx(&self, tx_id: u64, now_ms: i64) {
        self.last_ack_tx_id.fetch_max(tx_id, Ordering::SeqCst);
        self.server_time_ms.fetch_max(now_ms, Ordering::SeqCst);
    }

    fn sync_player_snapshot(&self, mut snap: PlayerSnapshot) -> PlayerSnapshot {
        let ack = self.last_ack_tx_id.load(Ordering::SeqCst);
        let ts = self.server_time_ms.load(Ordering::SeqCst);
        snap.ack_tx(ack, ts);
        snap
    }

    fn emit_scene_key_input(&self, key: NavigationKey, repeat: bool) {
        let now_ms = self.monotonic_now_ms();
        self.scene_actor
            .dispatch_event(TvOsHostEvent::key_input(key, repeat), now_ms);
    }

    fn emit_core_event(&self, event: CoreEvent) {
        let now_ms = self.monotonic_now_ms();
        self.scene_actor
            .dispatch_event(TvOsHostEvent::from(event.clone()), now_ms);
        let _ = self.events_tx.send(event);
    }

    fn current_quick_resume_capsules(&self) -> Vec<QuickResumeCapsule> {
        self.quick_resume
            .list("default")
            .map(|entries| entries.into_iter().map(|e| e.capsule).collect())
            .unwrap_or_default()
    }

    fn pause_and_save_quick_resume(&self, now_ms: i64) {
        let snap = self.player.snapshot();
        if snap.mode == PlaybackMode::Idle {
            return;
        }
        if !snap.paused
            && let Ok(paused_snap) = self.player.set_paused(true, now_ms)
        {
            let synced = self.sync_player_snapshot(paused_snap);
            self.emit_core_event(CoreEvent::PlayerState { player: synced });
        }

        let app_id = snap.source_app.unwrap_or(SourceApp::Sweettv);
        let media_ref = if let Some(ref cid) = snap.channel_id {
            Some(MediaRef {
                kind: if snap.mode == PlaybackMode::Archive {
                    MediaRefKind::Archive
                } else {
                    MediaRefKind::Channel
                },
                id: cid.clone(),
                position_ms: snap.position_ms,
            })
        } else {
            snap.content_id.as_ref().map(|id| MediaRef {
                kind: if app_id == SourceApp::Youtube {
                    MediaRefKind::Youtube
                } else {
                    MediaRefKind::Vod
                },
                id: id.clone(),
                position_ms: snap.position_ms,
            })
        };

        let capsule = QuickResumeCapsule {
            app_id,
            section: if snap.channel_id.is_some() {
                "channels".to_owned()
            } else {
                "movies".to_owned()
            },
            filter: "main".to_owned(),
            focus_key: snap
                .channel_id
                .clone()
                .or_else(|| snap.content_id.clone())
                .unwrap_or_else(|| "home".to_owned()),
            scroll_index: 0,
            nav_stack: Vec::new(),
            media_ref,
            snapshot_uri: snap.poster_uri.clone(),
            updated_at_ms: now_ms,
        };

        let _ = self.quick_resume.save("default", &capsule, None);
        let _ = self
            .ram_store
            .put_capsule(&format!("{app_id:?}:default"), capsule, None);
        self.emit_core_event(CoreEvent::QuickResumeList {
            capsules: self.current_quick_resume_capsules(),
        });
    }

    fn current_cast_snapshot(&self) -> CastStateSnapshot {
        let active = self.mutable.lock().expect("mutable lock").active_cast_kind;
        let mut snap = self.arbitrator.current_state();
        if active == Some(CastReceiverKind::Airplay) && snap.pin_code.is_none() {
            snap.pin_code = Some("4829".to_owned());
        }
        snap
    }

    fn save_vod_resume_if_needed(&self, snap: &PlayerSnapshot, now_ms: i64) -> bool {
        if snap.mode != PlaybackMode::Vod {
            return false;
        }
        let Some(ref content_id) = snap.content_id else {
            return false;
        };
        let duration_ms = snap.window.max_seek_ms;
        if duration_ms <= 0 {
            return false;
        }
        let app_str = match snap.source_app {
            Some(SourceApp::Youtube) => "youtube",
            _ => "sweettv",
        };
        let key = if let Some(ref ep_id) = snap.episode_id {
            format!("vod:{content_id}:{ep_id}")
        } else {
            format!("{app_str}:{content_id}")
        };
        if contains_secret_pattern(&key) {
            return false;
        }
        let done = snap.position_ms >= (duration_ms - 30_000).max(1);
        let meta = serde_json::json!({
            "title": snap.title.clone().unwrap_or_default(),
            "thumb": snap.poster_uri.clone().unwrap_or_default(),
        });
        let _ = self.state_store.upsert_resume(
            &key,
            app_str,
            snap.position_ms,
            duration_ms,
            done,
            (now_ms as f64) / 1000.0,
            Some(&meta),
        );
        self.sweettv.invalidate_section("continue");
        if let Ok(mut guard) = self.mutable.lock() {
            guard.system.resume_positions.insert(
                key,
                tvos_protocol::ResumePosition {
                    position_ms: snap.position_ms,
                    duration_ms,
                    updated_at_ms: now_ms,
                },
            );
        }
        true
    }

    pub fn last_activity_ms(&self) -> i64 {
        self.last_activity_ms.load(Ordering::SeqCst)
    }

    pub fn record_activity(&self, now_ms: i64) {
        self.last_activity_ms.fetch_max(now_ms, Ordering::SeqCst);
    }

    fn is_user_activity_command(cmd: &ClientCommand) -> bool {
        !matches!(
            cmd,
            ClientCommand::CecControl {
                action: CecControlAction::Standby,
                ..
            } | ClientCommand::SubscribeEpg { .. }
                | ClientCommand::LoadCatalog { .. }
                | ClientCommand::InjectMockFault { .. }
        )
    }

    fn wake_from_standby_if_needed(&self) {
        if self.arbitrator.current_state().owner != CastOwner::Standby {
            return;
        }
        match self.cec.wake() {
            Ok(new_cec) => {
                let sys = {
                    let mut guard = self.mutable.lock().expect("mutable lock");
                    guard.system.cec_state = new_cec;
                    guard.system.clone()
                };
                let _ = self.release_cast_to_shell();
                self.emit_core_event(CoreEvent::SystemState { system: sys });
            }
            Err(err) => {
                tracing::warn!(error = %err, "auto-wake CEC command failed; restoring shell");
                let _ = self.release_cast_to_shell();
            }
        }
    }

    /// Evaluates inactivity timeout and transitions to `Standby` + HDMI-CEC TV sleep if idle.
    pub fn check_idle_standby(&self, now_ms: i64) -> bool {
        if self.idle_standby_ms <= 0 {
            return false;
        }
        let prev_state = self.arbitrator.current_state();
        if prev_state.owner != CastOwner::Shell {
            return false;
        }
        let snap = self.player.snapshot();
        if snap.mode != PlaybackMode::Idle && !snap.paused {
            self.record_activity(now_ms);
            return false;
        }
        let idle_for_ms = now_ms.saturating_sub(self.last_activity_ms());
        if idle_for_ms < self.idle_standby_ms {
            return false;
        }

        if snap.mode != PlaybackMode::Idle
            && let Ok(stopped) = self
                .player
                .execute_command(&ClientCommand::StopPlayback { tx_id: 0 }, now_ms)
        {
            self.arbitrator.set_playing(false);
            let synced = self.sync_player_snapshot(stopped);
            self.emit_core_event(CoreEvent::PlayerState { player: synced });
        }

        if let Ok(cast_snap) = self.arbitrator.acquire_cast(
            CastOwner::Standby,
            "idle-standby",
            None,
            None,
        ) {
            match self.cec.standby() {
                Ok(new_cec) => {
                    let sys = {
                        let mut guard = self.mutable.lock().expect("mutable lock");
                        guard.system.cec_state = new_cec;
                        guard.system.clone()
                    };
                    self.emit_core_event(CoreEvent::SystemState { system: sys });
                }
                Err(err) => {
                    tracing::warn!(error = %err, "auto-standby CEC command failed");
                }
            }
            self.apply_display_os_transition(&prev_state, DisplayState::Standby, None);
            self.emit_core_event(CoreEvent::CastState { cast: cast_snap });
            return true;
        }
        false
    }

    async fn execute_command(&self, cmd: ClientCommand) -> Vec<CoreEvent> {
        let now_ms = self.monotonic_now_ms();
        if Self::is_user_activity_command(&cmd) {
            self.record_activity(now_ms);
            if !matches!(
                cmd,
                ClientCommand::CecControl {
                    action: CecControlAction::Wake,
                    ..
                }
            ) {
                self.wake_from_standby_if_needed();
            }
        }

        // Check INJECT_MOCK_FAULT on tx-bearing commands
        if let Some(tx_id) = cmd.tx_id() {
            let fault = {
                let mut guard = self.mutable.lock().expect("mutable lock");
                guard.mock_fault.next_command_error.take()
            };
            if let Some(code) = fault {
                return vec![CoreEvent::CommandError {
                    tx_id,
                    code,
                    message: format!("Injected mock fault: {code:?}"),
                }];
            }
        }

        match cmd {
            ClientCommand::SubscribeEpg {
                channel_ids,
                from_ms,
                to_ms,
                request_id,
            } => {
                self.handle_subscribe_epg(channel_ids, from_ms, to_ms, request_id, now_ms)
                    .await;
                Vec::new()
            }
            ClientCommand::LoadCatalog {
                source,
                section,
                folder_id,
                filter,
                sort,
                query,
                search_kind,
                offset,
                limit,
                request_id,
            } => {
                self.handle_load_catalog(
                    source,
                    section,
                    folder_id,
                    filter,
                    sort,
                    query,
                    search_kind,
                    offset.unwrap_or(0),
                    limit.unwrap_or(50),
                    request_id,
                    now_ms,
                )
                .await;
                Vec::new()
            }
            ClientCommand::LoadVodDetail {
                tx_id,
                app_id,
                item_id,
            } => {
                self.handle_load_vod_detail(tx_id, app_id, item_id, now_ms)
                    .await
            }
            ClientCommand::SendText {
                tx_id,
                text,
                submit,
            } => {
                if text.chars().count() > 160 {
                    return vec![CoreEvent::CommandError {
                        tx_id,
                        code: CommandErrorCode::InvalidCommand,
                        message: "text exceeds 160 characters".to_owned(),
                    }];
                }
                if contains_secret_pattern(&text) {
                    return vec![CoreEvent::CommandError {
                        tx_id,
                        code: CommandErrorCode::InvalidCommand,
                        message: "secret pattern refused in text".to_owned(),
                    }];
                }
                self.record_ack_tx(tx_id, now_ms);
                self.emit_core_event(CoreEvent::TextInput {
                    tx_id,
                    text,
                    submit,
                });
                Vec::new()
            }
            other => self.execute_command_sync(other, now_ms),
        }
    }

    fn execute_command_sync(&self, cmd: ClientCommand, now_ms: i64) -> Vec<CoreEvent> {

        match cmd {
            ClientCommand::PlayChannel { .. }
            | ClientCommand::PlayContent { .. }
            | ClientCommand::SeekTo { .. }
            | ClientCommand::SetPaused { .. }
            | ClientCommand::SetSpeed { .. }
            | ClientCommand::StepProgram { .. }
            | ClientCommand::StopPlayback { .. }
            | ClientCommand::SetVolume { .. } => {
                let prev_snap = self.player.snapshot();
                let should_save_resume = matches!(
                    cmd,
                    ClientCommand::PlayChannel { .. }
                        | ClientCommand::PlayContent { .. }
                        | ClientCommand::SetPaused { .. }
                        | ClientCommand::StopPlayback { .. }
                );
                let tx_id = cmd.tx_id().expect("player commands carry txId");
                match self.player.execute_command(&cmd, now_ms) {
                    Ok(snap) => {
                        self.record_ack_tx(tx_id, now_ms);
                        let synced = self.sync_player_snapshot(snap.clone());
                        self.arbitrator.set_playing(synced.mode != PlaybackMode::Idle);
                        let resume_saved = if should_save_resume {
                            if matches!(cmd, ClientCommand::SetPaused { .. }) {
                                self.save_vod_resume_if_needed(&synced, now_ms)
                            } else {
                                self.save_vod_resume_if_needed(&prev_snap, now_ms)
                            }
                        } else {
                            false
                        };
                        self.emit_core_event(CoreEvent::PlayerState { player: synced });
                        if resume_saved {
                            let sys = self.mutable.lock().expect("mutable lock").system.clone();
                            self.emit_core_event(CoreEvent::SystemState { system: sys });
                        }
                        Vec::new()
                    }
                    Err(err) => vec![CoreEvent::CommandError {
                        tx_id,
                        code: err.code,
                        message: err.message,
                    }],
                }
            }
            ClientCommand::ToggleFavourite { tx_id, fav_key } => {
                if contains_secret_pattern(&fav_key) {
                    return vec![CoreEvent::CommandError {
                        tx_id,
                        code: CommandErrorCode::InvalidCommand,
                        message: "invalid favourite key".to_owned(),
                    }];
                }
                let (sys_snapshot, updated_channels) = {
                    let mut guard = self.mutable.lock().expect("mutable lock");
                    if let Some(pos) = guard.system.favourites.iter().position(|k| k == &fav_key) {
                        guard.system.favourites.remove(pos);
                        let _ = self.state_store.delete_favourite(&fav_key);
                    } else {
                        guard.system.favourites.push(fav_key.clone());
                        let app = if fav_key.starts_with("yt:") {
                            "youtube"
                        } else {
                            "sweettv"
                        };
                        let (fav_title, fav_thumb) = if let Some(cid) = fav_key.strip_prefix("ch:")
                            && let Some(ch) = guard.channels.iter().find(|c| c.id == cid)
                        {
                            (ch.title.clone(), ch.logo_uri.clone())
                        } else if let Ok(Some(detail)) = self.sweet_store.get_title_detail(&fav_key)
                        {
                            let t = detail
                                .get("title")
                                .and_then(serde_json::Value::as_str)
                                .filter(|s| !s.is_empty())
                                .unwrap_or(&fav_key)
                                .to_owned();
                            let th = detail
                                .get("poster")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_owned();
                            (t, th)
                        } else {
                            (fav_key.clone(), String::new())
                        };
                        let _ = self.state_store.set_favourite(
                            &fav_key,
                            app,
                            &fav_title,
                            &fav_thumb,
                            None,
                            (now_ms as f64) / 1000.0,
                        );
                    }
                    let favs = guard.system.favourites.clone();
                    for ch in &mut guard.channels {
                        ch.favourite = Some(favs.iter().any(|k| k == &format!("ch:{}", ch.id)));
                    }
                    (guard.system.clone(), guard.channels.clone())
                };
                let _ = self.ram_store.set_channels(updated_channels);
                self.sweettv.invalidate_section("favourites");
                self.record_ack_tx(tx_id, now_ms);
                self.emit_core_event(CoreEvent::SystemState {
                    system: sys_snapshot,
                });
                Vec::new()
            }
            ClientCommand::SaveQuickResume { capsule } => {
                if let Ok(val) = serde_json::to_value(&capsule)
                    && guard_no_secrets(&val, "quick_resume").is_ok()
                {
                    let mut clean = capsule;
                    if clean.updated_at_ms == 0 {
                        clean.updated_at_ms = now_ms;
                    }
                    let _ = self.quick_resume.save("default", &clean, None);
                    let _ = self.ram_store.put_capsule(
                        &format!("{:?}:default", clean.app_id),
                        clean,
                        None,
                    );
                    self.emit_core_event(CoreEvent::QuickResumeList {
                        capsules: self.current_quick_resume_capsules(),
                    });
                }
                Vec::new()
            }
            ClientCommand::KeyInput { key, repeat } => {
                if key == NavigationKey::Home && !repeat {
                    self.scene_actor.hide_cursor();
                }
                self.emit_scene_key_input(key, repeat);
                Vec::new()
            }
            ClientCommand::CastControl {
                tx_id,
                action,
                app_name,
            } => match action {
                CastControlAction::LaunchWebapp => {
                    let app = app_name.unwrap_or(WebAppName::Netflix);
                    let prev_state = self.arbitrator.current_state();
                    if let Ok(mut snap) =
                        self.arbitrator
                            .acquire_cast(CastOwner::Webapp, "webapp", None, Some(app))
                    {
                        self.apply_display_os_transition(&prev_state, DisplayState::WebApp, Some(app));
                        snap.since_ms = now_ms;
                        self.pause_and_save_quick_resume(now_ms);
                        self.record_ack_tx(tx_id, now_ms);
                        self.emit_core_event(CoreEvent::CastState { cast: snap });
                        Vec::new()
                    } else {
                        vec![CoreEvent::CommandError {
                            tx_id,
                            code: CommandErrorCode::InvalidCommand,
                            message: "cast lease busy".to_owned(),
                        }]
                    }
                }
                CastControlAction::ReturnShell | CastControlAction::StopCast => {
                    self.record_ack_tx(tx_id, now_ms);
                    let _ = self.release_cast_to_shell();
                    Vec::new()
                }
            },
            ClientCommand::CecControl { tx_id, action } => {
                let res = match action {
                    CecControlAction::Standby => self.cec.standby(),
                    CecControlAction::Wake => self.cec.wake(),
                };
                match res {
                    Ok(new_cec) => {
                        self.record_ack_tx(tx_id, now_ms);
                        let sys = {
                            let mut guard = self.mutable.lock().expect("mutable lock");
                            guard.system.cec_state = new_cec;
                            guard.system.clone()
                        };
                        match action {
                            CecControlAction::Standby => {
                                let prev_state = self.arbitrator.current_state();
                                if prev_state.owner == CastOwner::Shell
                                    && let Ok(cast_snap) = self.arbitrator.acquire_cast(
                                        CastOwner::Standby,
                                        "standby",
                                        None,
                                        None,
                                    )
                                {
                                    self.apply_display_os_transition(
                                        &prev_state,
                                        DisplayState::Standby,
                                        None,
                                    );
                                    self.emit_core_event(CoreEvent::CastState { cast: cast_snap });
                                }
                            }
                            CecControlAction::Wake => {
                                if self.arbitrator.current_state().owner == CastOwner::Standby {
                                    let _ = self.release_cast_to_shell();
                                }
                            }
                        }
                        self.emit_core_event(CoreEvent::SystemState { system: sys });
                        Vec::new()
                    }
                    Err(err) => vec![CoreEvent::CommandError {
                        tx_id,
                        code: CommandErrorCode::CecUnavailable,
                        message: err.to_string(),
                    }],
                }
            }
            ClientCommand::OnboardingAction {
                tx_id,
                service,
                flow,
                action,
                step,
                tick_id,
                checks,
                credentials,
            } => {
                if let Some(ref tid) = tick_id
                    && contains_secret_pattern(tid)
                {
                    return vec![CoreEvent::CommandError {
                        tx_id,
                        code: CommandErrorCode::InvalidCommand,
                        message: "secret pattern refused in tickId".to_owned(),
                    }];
                }
                if let Some(ref c) = credentials && (c.api_key.trim().is_empty() || c.client_id.trim().is_empty() || c.client_secret.trim().is_empty()) {
                    return vec![CoreEvent::CommandError { tx_id, code: CommandErrorCode::InvalidCommand, message: "empty credentials".into() }];
                }
                let checks = checks.or_else(|| credentials.as_ref().map(|_| tvos_protocol::YtKeyChecks { key: true, client_id: true, secret: true }));
                match self.try_onboarding_special(service, flow, action, credentials, now_ms) {
                    Ok(true) => { self.record_ack_tx(tx_id, now_ms); return Vec::new(); }
                    Ok(false) => {}
                    Err(message) => return vec![CoreEvent::CommandError { tx_id, code: CommandErrorCode::InvalidCommand, message }],
                }
                let input = OnboardingActionInput {
                    service,
                    flow,
                    action,
                    step,
                    tick_id,
                    checks,
                };
                match self.onboarding.handle_action(input, now_ms) {
                    Ok(ev) => {
                        self.record_ack_tx(tx_id, now_ms);
                        let done = match ev { CoreEvent::OnboardingState { ref docs } => docs.iter().find(|d| d.service == service && d.state == tvos_protocol::OnboardingState::Done).map(|d| d.flow), _ => None };
                        self.emit_core_event(ev);
                        if done == Some(OnboardingFlow::Signin) { self.finish_signin_done(service, now_ms); }
                        else if done == Some(OnboardingFlow::Keys) && service == SourceApp::Youtube {
                            let sys = { let mut g = self.mutable.lock().expect("lock"); g.system.yt_keys_configured = true; g.system.clone() };
                            self.youtube.invalidate_all(); self.emit_core_event(CoreEvent::SystemState { system: sys });
                        }
                        Vec::new()
                    }
                    Err(err) => vec![CoreEvent::CommandError {
                        tx_id,
                        code: CommandErrorCode::InvalidCommand,
                        message: err.to_string(),
                    }],
                }
            }
            ClientCommand::SetSystemPref {
                tx_id,
                lang,
                audio_out,
                quality_cap,
                active_yt_profile_id,
            } => {
                if let Some(ref pid) = active_yt_profile_id
                    && contains_secret_pattern(pid)
                {
                    return vec![CoreEvent::CommandError {
                        tx_id,
                        code: CommandErrorCode::InvalidCommand,
                        message: "secret pattern refused in activeYtProfileId".to_owned(),
                    }];
                }

                if let Some(audio) = audio_out {
                    let _ = self
                        .pipewire
                        .lock()
                        .expect("pipewire lock")
                        .switch_output(audio, true);
                }

                let mut updated_player: Option<PlayerSnapshot> = None;
                if let Some(cap) = quality_cap
                    && let Ok(snap) = self.player.set_system_quality_cap(cap)
                {
                    updated_player = Some(snap);
                }

                let (sys_snapshot, lang_changed, cap_changed, yt_profile_changed) = {
                    let mut guard = self.mutable.lock().expect("mutable lock");
                    let mut lang_changed = false;
                    let mut cap_changed = false;
                    let mut yt_profile_changed = false;
                    if let Some(l) = lang {
                        if guard.system.lang != l {
                            lang_changed = true;
                            guard.epg_fetched_at_ms = 0;
                        }
                        guard.system.lang = l;
                        let _ = self.state_store.set_pref("lang", &format!("{l:?}"));
                    }
                    if let Some(audio) = audio_out {
                        guard.system.audio_out = audio;
                        let _ = self.state_store.set_pref("audioOut", &format!("{audio:?}"));
                    }
                    if let Some(cap) = quality_cap {
                        if guard.system.quality_cap != cap {
                            cap_changed = true;
                        }
                        guard.system.quality_cap = cap;
                        let _ = self.state_store.set_pref("qualityCap", &format!("{cap:?}"));
                    }
                    if let Some(pid) = active_yt_profile_id {
                        let next_pid = if pid.is_empty() { None } else { Some(pid) };
                        if guard.system.active_yt_profile_id != next_pid {
                            yt_profile_changed = true;
                        }
                        guard.system.active_yt_profile_id = next_pid;
                    }
                    (guard.system.clone(), lang_changed, cap_changed, yt_profile_changed)
                };

                if lang_changed {
                    self.sweettv.invalidate_for_locale_change();
                    self.youtube.invalidate_all();
                } else {
                    if cap_changed {
                        self.sweettv.invalidate_vod_detail_cache();
                    }
                    if yt_profile_changed {
                        self.youtube.invalidate_all();
                    }
                }

                self.record_ack_tx(tx_id, now_ms);
                self.emit_core_event(CoreEvent::SystemState {
                    system: sys_snapshot,
                });
                if let Some(p) = updated_player {
                    let synced = self.sync_player_snapshot(p);
                    self.emit_core_event(CoreEvent::PlayerState { player: synced });
                }
                Vec::new()
            }
            ClientCommand::MockSimulateCast { owner, app_name } => {
                match owner {
                    CastOwner::Airplay => {
                        let _ = self.trigger_cast_takeover(
                            CastReceiverKind::Airplay,
                            Some("iPhone 15 Pro"),
                        );
                    }
                    CastOwner::Miracast => {
                        let _ = self.trigger_cast_takeover(
                            CastReceiverKind::Miracast,
                            Some("Windows-PC"),
                        );
                    }
                    CastOwner::Webapp => {
                        let app = app_name.unwrap_or(WebAppName::Netflix);
                        let prev_state = self.arbitrator.current_state();
                        if let Ok(mut snap) =
                            self.arbitrator
                                .acquire_cast(CastOwner::Webapp, "webapp", None, Some(app))
                        {
                            self.apply_display_os_transition(&prev_state, DisplayState::WebApp, Some(app));
                            snap.since_ms = now_ms;
                            self.pause_and_save_quick_resume(now_ms);
                            self.emit_core_event(CoreEvent::CastState { cast: snap });
                        }
                    }
                    CastOwner::Standby => {
                        let prev_state = self.arbitrator.current_state();
                        if let Ok(mut snap) =
                            self.arbitrator
                                .acquire_cast(CastOwner::Standby, "standby", None, None)
                        {
                            self.apply_display_os_transition(&prev_state, DisplayState::Standby, None);
                            snap.since_ms = now_ms;
                            self.emit_core_event(CoreEvent::CastState { cast: snap });
                        }
                    }
                    CastOwner::Shell => {
                        let _ = self.release_cast_to_shell();
                    }
                }
                Vec::new()
            }
            ClientCommand::InjectMockFault {
                fault,
                code,
                latency_ms,
            } => {
                let mut guard = self.mutable.lock().expect("mutable lock");
                match fault {
                    MockFaultKind::NextCommandError => {
                        guard.mock_fault.next_command_error =
                            Some(code.unwrap_or(CommandErrorCode::StreamUnavailable));
                    }
                    MockFaultKind::LatencyMs => {
                        guard.mock_fault.latency_ms = latency_ms.unwrap_or(60);
                    }
                    MockFaultKind::Clear => {
                        guard.mock_fault.next_command_error = None;
                        guard.mock_fault.latency_ms = 0;
                    }
                }
                Vec::new()
            }
            ClientCommand::SetPreviewStream { .. }
            | ClientCommand::SubscribeEpg { .. }
            | ClientCommand::LoadCatalog { .. }
            | ClientCommand::LoadVodDetail { .. }
            | ClientCommand::SendText { .. } => Vec::new(),
        }
    }

    async fn handle_subscribe_epg(
        &self,
        channel_ids: Vec<String>,
        from_ms: i64,
        to_ms: i64,
        request_id: Option<u64>,
        now_ms: i64,
    ) {
        let (lang, epg_fetched_at_ms, initial_slices) = {
            let guard = self.mutable.lock().expect("mutable lock");
            let slices: Vec<(String, Vec<EpgProgram>)> = channel_ids
                .iter()
                .map(|cid| {
                    let programs = guard
                        .epg_by_channel
                        .get(cid)
                        .map(|list| {
                            list.iter()
                                .filter(|p| p.end_ms >= from_ms && p.start_ms <= to_ms)
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default();
                    (cid.clone(), programs)
                })
                .collect();
            (guard.system.lang, guard.epg_fetched_at_ms, slices)
        };

        let now_s = now_ms / 1000;
        let today_key = day_key_from_ts(now_s);

        let mut days_to_fetch: Vec<(String, String, i64)> = Vec::new();
        if self.sweettv_live && to_ms >= from_ms {
            let start_day_s = from_ms.div_euclid(1000).div_euclid(86_400) * 86_400;
            let end_day_s = to_ms.div_euclid(1000).div_euclid(86_400) * 86_400;
            for (cid, _) in &initial_slices {
                let mut day_s = start_day_s;
                let mut days_checked = 0usize;
                while day_s <= end_day_s && days_checked < 14 {
                    let day_key = day_key_from_ts(day_s);
                    let fresh_ttl = if day_key == today_key {
                        LIVE_EPG_FRESH_TTL_SECS
                    } else {
                        ARCHIVE_EPG_FRESH_TTL_SECS
                    };
                    let fetched_at = self
                        .sweet_store
                        .get_epg_day_fetched_at(cid, &day_key)
                        .ok()
                        .flatten();
                    let needs_fetch = match fetched_at {
                        None => true,
                        Some(ts) => (now_s - ts) >= fresh_ttl || ts > now_s,
                    };
                    if needs_fetch {
                        days_to_fetch.push((cid.clone(), day_key, day_s + 43_200));
                    }
                    day_s += 86_400;
                    days_checked += 1;
                }
            }
        }

        let will_revalidate = !days_to_fetch.is_empty();
        for (channel_id, programs) in &initial_slices {
            let ch_reval = will_revalidate && days_to_fetch.iter().any(|(c, _, _)| c == channel_id);
            self.emit_core_event(CoreEvent::EpgSlice {
                channel_id: channel_id.clone(),
                programs: programs.clone(),
                request_id,
                stale: Some(ch_reval),
                revalidating: Some(ch_reval),
                fetched_at_ms: (epg_fetched_at_ms > 0).then_some(epg_fetched_at_ms),
            });
        }

        if !will_revalidate {
            return;
        }

        // Spawn EPG backfill/revalidation asynchronously so KEY_INPUT is never blocked.
        let sweet_store = Arc::clone(&self.sweet_store);
        let sweettv = Arc::clone(&self.sweettv);
        let mutable = Arc::clone(&self.mutable);
        let player = Arc::clone(&self.player);
        let ram_store = Arc::clone(&self.ram_store);
        let bus = self.event_bus();
        let bg_sem = Arc::clone(&self.bg_semaphore);

        tokio::spawn(async move {
            let _permit = bg_sem.acquire_owned().await.ok();
            let backfilled: HashMap<String, Vec<EpgProgram>> =
                tokio::task::spawn_blocking(move || {
                    let mut by_ch: HashMap<String, Vec<EpgProgram>> = HashMap::new();
                    for (cid, day_key, moment_s) in days_to_fetch {
                        let fetched_at = sweet_store
                            .get_epg_day_fetched_at(&cid, &day_key)
                            .ok()
                            .flatten();
                        let fresh_ttl = if day_key == today_key {
                            LIVE_EPG_FRESH_TTL_SECS
                        } else {
                            ARCHIVE_EPG_FRESH_TTL_SECS
                        };
                        let stored_fresh =
                            fetched_at.is_some_and(|ts| (0..fresh_ttl).contains(&(now_s - ts)));
                        let day_progs: Vec<EpgProgram> = if stored_fresh {
                            sweet_store
                                .channel_day(&cid, &day_key, now_s)
                                .unwrap_or_default()
                                .into_iter()
                                .filter_map(|v| stored_day_value_to_epg_program(&v, lang))
                                .collect()
                        } else {
                            sweettv
                                .load_day_epg(&cid, moment_s, lang, now_s)
                                .unwrap_or_default()
                        };
                        if !day_progs.is_empty() {
                            by_ch.entry(cid).or_default().extend(day_progs);
                        }
                    }
                    by_ch
                })
                .await
                .unwrap_or_default();

            if backfilled.is_empty() {
                return;
            }

            let fresh_ms = bus.monotonic_now_ms();
            let (all_programs, updated_slices, full_slices) = {
                let mut guard = mutable.lock().expect("mutable lock");
                guard.epg_fetched_at_ms = fresh_ms;
                let mut updated = Vec::new();
                let mut full = Vec::new();
                for (cid, new_progs) in backfilled {
                    let entry = guard.epg_by_channel.entry(cid.clone()).or_default();
                    for np in new_progs {
                        if let Some(existing) = entry.iter_mut().find(|p| p.id == np.id) {
                            *existing = np;
                        } else {
                            entry.push(np);
                        }
                    }
                    entry.sort_by(|a, b| a.start_ms.cmp(&b.start_ms).then_with(|| a.id.cmp(&b.id)));
                    let window: Vec<EpgProgram> = entry
                        .iter()
                        .filter(|p| p.end_ms >= from_ms && p.start_ms <= to_ms)
                        .cloned()
                        .collect();
                    updated.push((cid.clone(), window));
                    full.push((cid, entry.clone()));
                }
                let flattened: Vec<EpgProgram> = guard
                    .epg_by_channel
                    .values()
                    .flat_map(|v| v.iter().cloned())
                    .collect();
                (flattened, updated, full)
            };

            player.register_epg(all_programs);
            for (cid, full_ch) in full_slices {
                let _ = ram_store.put_epg_slice(&cid, full_ch);
            }
            for (channel_id, programs) in updated_slices {
                bus.emit(CoreEvent::EpgSlice {
                    channel_id,
                    programs,
                    request_id,
                    stale: Some(false),
                    revalidating: Some(false),
                    fetched_at_ms: Some(fresh_ms),
                });
            }
        });
    }

    async fn handle_load_vod_detail(
        &self,
        tx_id: u64,
        app_id: SourceApp,
        item_id: String,
        now_ms: i64,
    ) -> Vec<CoreEvent> {
        if item_id.trim().is_empty() || contains_secret_pattern(&item_id) {
            return vec![CoreEvent::CommandError {
                tx_id,
                code: CommandErrorCode::InvalidCommand,
                message: "invalid itemId".to_owned(),
            }];
        }
        if app_id != SourceApp::Sweettv {
            return vec![CoreEvent::CommandError {
                tx_id,
                code: CommandErrorCode::InvalidCommand,
                message: "VOD detail is not supported for this app".to_owned(),
            }];
        }
        if let Err(err) = SweetTvService::<Arc<dyn SweetHttpClient>>::validate_vod_item_id(&item_id)
        {
            return vec![CoreEvent::CommandError {
                tx_id,
                code: CommandErrorCode::InvalidCommand,
                message: err.to_string(),
            }];
        }

        let (lang, quality_cap) = {
            let guard = self.mutable.lock().expect("mutable lock");
            (guard.system.lang, guard.system.quality_cap)
        };
        let now_s = now_ms / 1000;

        // Fast-path: serve fresh or stale VOD detail immediately from RAM/SQLite SWR cache.
        match self
            .sweettv
            .try_lookup_vod_detail(&item_id, lang, quality_cap, now_s)
        {
            VodDetailCacheLookup::Fresh {
                item,
                fetched_at_ms,
            } => {
                self.record_ack_tx(tx_id, now_ms);
                self.player.register_content(item.clone());
                self.emit_core_event(CoreEvent::VodDetail {
                    tx_id,
                    app_id,
                    item,
                    stale: Some(false),
                    revalidating: Some(false),
                    fetched_at_ms: Some(fetched_at_ms),
                });
                return Vec::new();
            }
            VodDetailCacheLookup::Stale {
                item,
                fetched_at_ms,
            } => {
                self.record_ack_tx(tx_id, now_ms);
                self.player.register_content(item.clone());
                self.emit_core_event(CoreEvent::VodDetail {
                    tx_id,
                    app_id,
                    item,
                    stale: Some(true),
                    revalidating: Some(true),
                    fetched_at_ms: Some(fetched_at_ms),
                });
                // Background SWR revalidation pushing fresh VodDetail via emit_core_event
                let sweettv = Arc::clone(&self.sweettv);
                let player = Arc::clone(&self.player);
                let bus = self.event_bus();
                let bg_sem = Arc::clone(&self.bg_semaphore);
                tokio::spawn(async move {
                    let _permit = bg_sem.acquire_owned().await.ok();
                    let res = tokio::task::spawn_blocking(move || {
                        sweettv.refresh_vod_detail_now(&item_id, lang, quality_cap, now_s)
                    })
                    .await;
                    if let Ok(Ok(fresh_item)) = res {
                        player.register_content(fresh_item.clone());
                        let fresh_ms = bus.monotonic_now_ms();
                        bus.emit(CoreEvent::VodDetail {
                            tx_id,
                            app_id,
                            item: fresh_item,
                            stale: Some(false),
                            revalidating: Some(false),
                            fetched_at_ms: Some(fresh_ms),
                        });
                    }
                });
                return Vec::new();
            }
            VodDetailCacheLookup::Miss => {}
        }

        // Cache miss: spawn asynchronously so KEY_INPUT is never blocked on upstream HTTP.
        let sweettv = Arc::clone(&self.sweettv);
        let player = Arc::clone(&self.player);
        let bus = self.event_bus();
        let bg_sem = Arc::clone(&self.bg_semaphore);
        let last_ack = Arc::clone(&self.last_ack_tx_id);

        tokio::spawn(async move {
            let _permit = bg_sem.acquire_owned().await.ok();
            let res = tokio::task::spawn_blocking(move || {
                sweettv.refresh_vod_detail_now(&item_id, lang, quality_cap, now_s)
            })
            .await;

            match res {
                Ok(Ok(item)) => {
                    last_ack.fetch_max(tx_id, Ordering::SeqCst);
                    let fresh_ms = bus.monotonic_now_ms();
                    player.register_content(item.clone());
                    bus.emit(CoreEvent::VodDetail {
                        tx_id,
                        app_id,
                        item,
                        stale: Some(false),
                        revalidating: Some(false),
                        fetched_at_ms: Some(fresh_ms),
                    });
                }
                Ok(Err(err)) => {
                    let code = match err {
                        SweetServiceError::InvalidArgument(_)
                        | SweetServiceError::SecretRefused(_) => CommandErrorCode::InvalidCommand,
                        _ => CommandErrorCode::StreamUnavailable,
                    };
                    bus.emit(CoreEvent::CommandError {
                        tx_id,
                        code,
                        message: err.to_string(),
                    });
                }
                Err(err) => {
                    bus.emit(CoreEvent::CommandError {
                        tx_id,
                        code: CommandErrorCode::StreamUnavailable,
                        message: format!("detail task failed: {err}"),
                    });
                }
            }
        });

        Vec::new()
    }

    #[allow(clippy::too_many_arguments)]
    async fn handle_load_catalog(
        &self,
        source: SourceApp,
        section: String,
        folder_id: Option<String>,
        filter: Option<String>,
        sort: Option<String>,
        query: Option<String>,
        search_kind: Option<tvos_protocol::SearchKind>,
        offset: usize,
        limit: usize,
        request_id: Option<u64>,
        now_ms: i64,
    ) {
        let (lang, quality_cap, yt_ctx) = {
            let guard = self.mutable.lock().expect("mutable lock");
            (
                guard.system.lang,
                guard.system.quality_cap,
                YouTubeAccountContext {
                    keys_configured: guard.system.yt_keys_configured,
                    signed_in: guard.system.yt_signed_in,
                    has_channel: guard.system.yt_has_channel.unwrap_or(YtHasChannel::Yes),
                },
            )
        };

        let effective_limit = limit.clamp(1, 50);
        let now_s = now_ms / 1000;
        let bus = self.event_bus();
        let bg_sem = Arc::clone(&self.bg_semaphore);

        match source {
            SourceApp::Sweettv => {
                let sweettv = Arc::clone(&self.sweettv);
                match sweettv.try_lookup_cached_catalog(
                    &section,
                    filter.as_deref(),
                    sort.as_deref(),
                    query.as_deref(),
                    offset,
                    effective_limit,
                    quality_cap,
                    lang,
                    now_s,
                ) {
                    CatalogCacheLookup::Fresh(mut ev) => {
                        set_catalog_request_id(&mut ev, request_id);
                        self.emit_core_event(ev);
                        return;
                    }
                    CatalogCacheLookup::Stale { event: mut ev } => {
                        set_catalog_request_id(&mut ev, request_id);
                        self.emit_core_event(ev);
                        // Silent background SWR revalidation pushing updated slice via emit_core_event
                        let sec_bg = section.clone();
                        let f_bg = filter.clone();
                        let s_bg = sort.clone();
                        let q_bg = query.clone();
                        tokio::spawn(async move {
                            let _permit = bg_sem.acquire_owned().await.ok();
                            let res = tokio::task::spawn_blocking(move || {
                                sweettv.refresh_catalog_now(
                                    &sec_bg,
                                    f_bg.as_deref(),
                                    s_bg.as_deref(),
                                    q_bg.as_deref(),
                                    offset,
                                    effective_limit,
                                    quality_cap,
                                    lang,
                                    now_s,
                                )
                            })
                            .await;
                            if let Ok(Ok(mut fresh_ev)) = res {
                                set_catalog_request_id(&mut fresh_ev, None);
                                bus.emit(fresh_ev);
                            }
                        });
                        return;
                    }
                    CatalogCacheLookup::Miss => {}
                }

                let sec = section.clone();
                let f_str = filter.clone();
                let s_str = sort.clone();
                let q_str = query.clone();
                tokio::spawn(async move {
                    let _permit = bg_sem.acquire_owned().await.ok();
                    let sec_bg = sec.clone();
                    let f_bg = f_str.clone();
                    let s_bg = s_str.clone();
                    let q_bg = q_str.clone();
                    let res = tokio::task::spawn_blocking(move || {
                        sweettv.refresh_catalog_now(
                            &sec_bg,
                            f_bg.as_deref(),
                            s_bg.as_deref(),
                            q_bg.as_deref(),
                            offset,
                            effective_limit,
                            quality_cap,
                            lang,
                            now_s,
                        )
                    })
                    .await;
                    match res {
                        Ok(Ok(mut ev)) => {
                            set_catalog_request_id(&mut ev, request_id);
                            bus.emit(ev);
                        }
                        Ok(Err(err)) => {
                            tracing::warn!(error = %err, section = %sec, "sweettv load_catalog error");
                            bus.emit(CoreEvent::CatalogSlice {
                                source: SourceApp::Sweettv,
                                section: sec,
                                folder_id: None,
                                items: Vec::new(),
                                total: 0,
                                offset: 0,
                                genres: None,
                                sort_modes: None,
                                categories: Some(sweettv_channel_tabs(lang)),
                                request_id,
                                filter: f_str,
                                sort: s_str,
                                query: q_str,
                                stale: Some(false),
                                revalidating: Some(false),
                                fetched_at_ms: Some(bus.monotonic_now_ms()),
                            });
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, section = %sec, "sweettv load_catalog task panicked");
                        }
                    }
                });
            }
            SourceApp::Youtube => {
                let youtube = Arc::clone(&self.youtube);
                match youtube.try_lookup_cached_catalog(
                    &section,
                    folder_id.as_deref(),
                    search_kind,
                    filter.as_deref(),
                    query.as_deref(),
                    offset,
                    effective_limit,
                    lang,
                    &yt_ctx,
                    now_s,
                ) {
                    YouTubeCacheLookup::Fresh(mut resp) => {
                        set_catalog_request_id(&mut resp.event, request_id);
                        self.emit_core_event(resp.event);
                        return;
                    }
                    YouTubeCacheLookup::Stale(mut resp) => {
                        set_catalog_request_id(&mut resp.event, request_id);
                        self.emit_core_event(resp.event);
                        let sec_bg = section.clone();
                        let f_id_bg = folder_id.clone();
                        let f_bg = filter.clone();
                        let q_bg = query.clone();
                        tokio::spawn(async move {
                            let _permit = bg_sem.acquire_owned().await.ok();
                            let res = tokio::task::spawn_blocking(move || {
                                youtube.refresh_catalog_now(
                                    &sec_bg,
                                    f_id_bg.as_deref(),
                                    search_kind,
                                    f_bg.as_deref(),
                                    q_bg.as_deref(),
                                    offset,
                                    effective_limit,
                                    lang,
                                    &yt_ctx,
                                    now_s,
                                )
                            })
                            .await;
                            if let Ok(Ok(mut fresh_resp)) = res {
                                set_catalog_request_id(&mut fresh_resp.event, None);
                                bus.emit(fresh_resp.event);
                            }
                        });
                        return;
                    }
                    YouTubeCacheLookup::Miss => {}
                }

                let sec = section.clone();
                let f_id = folder_id.clone();
                let f_str = filter.clone();
                let q_str = query.clone();
                tokio::spawn(async move {
                    let _permit = bg_sem.acquire_owned().await.ok();
                    let sec_bg = sec.clone();
                    let f_id_bg = f_id.clone();
                    let f_bg = f_str.clone();
                    let q_bg = q_str.clone();
                    let res = tokio::task::spawn_blocking(move || {
                        youtube.refresh_catalog_now(
                            &sec_bg,
                            f_id_bg.as_deref(),
                            search_kind,
                            f_bg.as_deref(),
                            q_bg.as_deref(),
                            offset,
                            effective_limit,
                            lang,
                            &yt_ctx,
                            now_s,
                        )
                    })
                    .await;
                    match res {
                        Ok(Ok(mut resp)) => {
                            set_catalog_request_id(&mut resp.event, request_id);
                            bus.emit(resp.event);
                        }
                        Ok(Err(err)) => {
                            tracing::warn!(error = %err, section = %sec, "youtube load_catalog error");
                            bus.emit(CoreEvent::CatalogSlice {
                                source: SourceApp::Youtube,
                                section: sec,
                                folder_id: f_id,
                                items: Vec::new(),
                                total: 0,
                                offset: 0,
                                genres: None,
                                sort_modes: None,
                                categories: None,
                                request_id,
                                filter: f_str,
                                sort: None,
                                query: q_str,
                                stale: Some(false),
                                revalidating: Some(false),
                                fetched_at_ms: Some(bus.monotonic_now_ms()),
                            });
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, section = %sec, "youtube load_catalog task panicked");
                        }
                    }
                });
            }
        }
    }
}

impl CoreBackend for CoreRuntime {
    fn initial_connect_events(&self) -> Vec<CoreEvent> {
        let now_ms = self.monotonic_now_ms();
        let player = self.sync_player_snapshot(self.player.snapshot());
        let (system, channels, epg_by_channel, epg_fetched_at_ms) = {
            let guard = self.mutable.lock().expect("mutable lock");
            (
                guard.system.clone(),
                guard.channels.clone(),
                guard.epg_by_channel.clone(),
                guard.epg_fetched_at_ms,
            )
        };
        let cast = self.current_cast_snapshot();
        let capsules = self.current_quick_resume_capsules();
        let onboarding_docs = self.onboarding.active_docs(now_ms);

        let mut events = Vec::with_capacity(5 + channels.len());
        events.push(CoreEvent::welcome(player, channels.clone()));
        events.push(CoreEvent::SystemState { system });
        events.push(CoreEvent::CastState { cast });
        events.push(CoreEvent::QuickResumeList { capsules });
        events.push(CoreEvent::OnboardingState {
            docs: onboarding_docs,
        });

        for ch in &channels {
            let programs = epg_by_channel.get(&ch.id).cloned().unwrap_or_default();
            events.push(CoreEvent::EpgSlice {
                channel_id: ch.id.clone(),
                programs,
                request_id: None,
                stale: Some(false),
                revalidating: Some(false),
                fetched_at_ms: (epg_fetched_at_ms > 0).then_some(epg_fetched_at_ms),
            });
        }
        events
    }

    fn subscribe_events(&self) -> broadcast::Receiver<CoreEvent> {
        self.events_tx.subscribe()
    }

    fn handle_command(&self, cmd: ClientCommand) -> BoxFuture<'_, Vec<CoreEvent>> {
        Box::pin(async move {
            let is_immediate = matches!(
                cmd,
                ClientCommand::InjectMockFault { .. }
                    | ClientCommand::KeyInput { .. }
                    | ClientCommand::SetPreviewStream { .. }
            );
            if !is_immediate {
                let latency_ms = self.mutable.lock().expect("mutable lock").mock_fault.latency_ms;
                if latency_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(latency_ms)).await;
                }
            }
            self.execute_command(cmd).await
        })
    }

    fn handle_touch_delta(&self, frame: TouchDeltaFrame) -> BoxFuture<'_, Vec<NavigationKey>> {
        Box::pin(async move {
            self.scene_actor.apply_touch_delta(frame);
            let outcome = self.input_arbiter.process_touch_delta(frame);
            for &key in &outcome.keys {
                self.emit_scene_key_input(key, false);
            }
            outcome.keys
        })
    }

    fn capture_preview_frame(&self) -> BoxFuture<'_, Option<PreviewFrame>> {
        Box::pin(async move {
            let now_ms = self.monotonic_now_ms();
            let drm_masked = self.player.snapshot().drm_protected.unwrap_or(false);
            let ts_ms = (self.boot_instant.elapsed().as_millis() as u64 & 0xFFFF_FFFF) as u32;
            self.scene_actor
                .capture_preview(drm_masked, now_ms, ts_ms)
                .await
        })
    }

    fn tick_playback(&self) -> BoxFuture<'_, Option<PlayerSnapshot>> {
        Box::pin(async move {
            let now_ms = self.monotonic_now_ms();
            let mono_ms = self.boot_instant.elapsed().as_millis() as i64;
            let current = self.player.snapshot();
            if current.mode == PlaybackMode::Idle {
                return None;
            }
            let outcome = self.player.tick(now_ms, mono_ms, None, false);
            let synced = self.sync_player_snapshot(outcome.snapshot);
            self.emit_core_event(CoreEvent::PlayerState {
                player: synced.clone(),
            });
            Some(synced)
        })
    }

    fn get_cache_webp(&self, cache_uri: &str) -> Option<Vec<u8>> {
        self.ram_store.get_webp(cache_uri)
    }

    fn put_cache_webp(&self, cache_uri: &str, bytes: Vec<u8>) {
        let _ = self.ram_store.put_image(cache_uri, &bytes);
    }

    fn image_proxy_allowlist(&self) -> Vec<String> {
        let mut hosts: Vec<String> = SWEETTV_IMAGE_HOSTS
            .iter()
            .map(|h| (*h).to_owned())
            .collect();
        for h in [
            "i.ytimg.com",
            "i9.ytimg.com",
            "yt3.ggpht.com",
            "yt3.googleusercontent.com",
            "lh3.googleusercontent.com",
        ] {
            hosts.push(h.to_owned());
        }
        hosts
    }

    fn health_info(&self) -> HealthSnapshot {
        let stats = self.ram_store.stats();
        HealthSnapshot {
            protocol_version: 1,
            cast_owner: self.current_cast_snapshot().owner,
            uptime_ms: Some(self.boot_instant.elapsed().as_millis() as u64),
            cache_entries: Some(stats.logo_count + stats.poster_count),
        }
    }
}

fn set_catalog_request_id(event: &mut CoreEvent, req_id: Option<u64>) {
    if let CoreEvent::CatalogSlice { request_id, .. } = event {
        *request_id = req_id;
    }
}

fn stored_day_value_to_epg_program(v: &serde_json::Value, locale: LocaleCode) -> Option<EpgProgram> {
    let id = v.get("id")?.as_str()?.to_owned();
    let cid = v.get("cid")?.as_str()?.to_owned();
    let raw_title = v.get("title")?.as_str()?;
    let title = strip_programme_prefix(raw_title, locale);
    let start_s = v.get("time_start")?.as_i64()?;
    let stop_s = v.get("time_stop")?.as_i64()?;
    let poster_uri = v
        .get("image_url")
        .or_else(|| v.get("preview"))
        .and_then(serde_json::Value::as_str)
        .map(strip_cloudflare_image_proxy)
        .filter(|s| !s.is_empty());
    let can_archive = v.get("can_archive").and_then(serde_json::Value::as_bool);
    let desc = v
        .get("description")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Some(EpgProgram {
        id,
        channel_id: cid,
        title,
        subtitle: desc,
        start_ms: start_s * 1000,
        end_ms: stop_s * 1000,
        poster_uri,
        can_archive,
    })
}

async fn spawn_inbound_input_listeners(rt_weak: std::sync::Weak<CoreRuntime>) {
    if let Ok(entries) = std::fs::read_dir("/dev/input") {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_event = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("event"));
            if !is_event {
                continue;
            }
            let weak_dev = rt_weak.clone();
            tokio::task::spawn_blocking(move || {
                let Ok(mut reader) = EvdevKeyReader::open(&path) else {
                    return;
                };
                while let Ok(Some(ev)) = reader.next_key_event() {
                    let Some(rt) = weak_dev.upgrade() else {
                        break;
                    };
                    let _ = rt.dispatch_inbound_key(ev);
                }
            });
        }
    }

    let Ok(mut child) = tokio::process::Command::new("cec-ctl")
        .arg("--monitor")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
    else {
        tracing::debug!("cec-ctl --monitor unavailable; skipping HDMI-CEC key listener");
        return;
    };
    let Some(stdout) = child.stdout.take() else {
        return;
    };
    use tokio::io::AsyncBufReadExt;
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let mut decoder = CecKeyDecoder::new();
    while let Ok(Some(line)) = lines.next_line().await {
        let Some(rt) = rt_weak.upgrade() else {
            break;
        };
        if let Some(ev) = decoder.decode_log_line(&line) {
            let _ = rt.dispatch_inbound_key(ev);
        }
    }
}

fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

struct TokenStoreSink<'a>(Option<&'a TokenStore>);

fn refresh_expired_tokens(ob: &OnboardingService, st: Option<&TokenStore>, cur: &tvos_store::AuthTokens, sw: &FixtureSweetTvAuthClient, yt: &FixtureYouTubeAuthClient, now: i64) {
    let sink = TokenStoreSink(st);
    if let Some(t) = cur.tokens.get("sweettv") && t.expires_at_ms > 0 && t.expires_at_ms <= now && !t.refresh_token.is_empty() { let _ = ob.refresh_sweettv_token(sw, &t.refresh_token, &sink, now); }
    if let (Some(t), Some(c)) = (cur.tokens.get("youtube"), cur.credentials.get("youtube")) && t.expires_at_ms > 0 && t.expires_at_ms <= now && !t.refresh_token.is_empty() {
        let _ = ob.refresh_youtube_token(yt, &YtCreds { api_key: c.api_key.clone(), client_id: c.client_id.clone(), client_secret: c.client_secret.clone() }, &t.refresh_token, &sink, now);
    }
}

fn store_err(e: impl std::fmt::Display) -> OnboardingError { OnboardingError::Service(e.to_string()) }
impl AuthCredentialSink for TokenStoreSink<'_> {
    fn save_sweettv_tokens(&self, t: &AuthTokenPair, now: i64) -> Result<(), OnboardingError> { self.save("sweettv", t, now) }
    fn save_youtube_tokens(&self, t: &AuthTokenPair, now: i64) -> Result<(), OnboardingError> { self.save("youtube", t, now) }
    fn save_youtube_credentials(&self, c: &YtCreds) -> Result<(), OnboardingError> {
        if let Some(s) = self.0 { s.save_credentials("youtube", CoreRuntime::to_api_creds(c)).map_err(store_err)?; }
        Ok(())
    }
    fn delete_service_tokens(&self, svc: SourceApp) -> Result<(), OnboardingError> {
        if let Some(s) = self.0 { s.clear_provider(service_slug(svc)).map_err(store_err)?; }
        Ok(())
    }
}
impl TokenStoreSink<'_> {
    fn save(&self, p: &str, t: &AuthTokenPair, now: i64) -> Result<(), OnboardingError> {
        if let Some(s) = self.0 { s.save_tokens(p, ServiceTokens { access_token: t.access_token.clone(), refresh_token: t.refresh_token.clone(), expires_at_ms: now + t.expires_in_secs.saturating_mul(1000) }).map_err(store_err)?; }
        Ok(())
    }
}

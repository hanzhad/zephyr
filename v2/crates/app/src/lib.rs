//! Zephyr V2 composition root and CLI argument parser.
//!
//! Wires all five V2 layers (OS, Data, Providers, Kernel, UI) exclusively via
//! constructor injection for offline `--sim` execution and `--smoke <target>`
//! dispatch.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use audio::{AudioOutput, AudioRouter};
use bytes::Bytes;
use catalog::{CatalogReadPort, MemCatalog};
use compositor::Compositor;
use contracts::common::{AssetId, AssetVariant, DeviceId, RectU32};
use contracts::data::{AssetLookupPort, DataError};
use contracts::display::{SurfaceError, ViewportSpec};
use contracts::os::{AudioError, AudioOutputKind, AudioRoute};
use contracts::provider::{EpgEntry, ProviderError, ProviderId, ResolvedStream};
use data_bundle::DataBundle;
use display::{CompositorMode, DisplayOutput, VideoInteropToken};
use display_sim::SimDisplayOutput;
use hal_cec::FakeCecInput;
use hal_input::FakeEvdevInput;
use hal_wifi::{FakeWifiStatus, NetworkStatus};
use http_port::{HostPolicy, HostScopedHttp, HttpError, HttpRequest, HttpResponse, HttpTransport};
use kernel::effect_executor::{EffectExecutor, StreamResolver};
use kernel::{Kernel, KernelBuilder};
use kernel_catalog::{CatalogBackend, CatalogSection, CatalogService, SearchResult};
use kernel_device::{
    AudioRouteInfo, AudioRouteKind, DeviceError, DevicePorts, DeviceService, NetworkSnapshot,
};
use kernel_eventbus::EventBus;
use kernel_playback::PlaybackService;
use kernel_ports::fake::FakeClock;
use kernel_ports::{OsCommandPort, PlaySpec, PortError};
use kernel_router::KernelRouter;
use kernel_transport_inproc::InProcTransport;
use os_runtime::OsRuntime;
use player_mpv::{FakeMpvDriver, MpvPlayer};
use provider_mock::MockProvider;
use provider_registry::ProviderRegistry;
use provider_sweettv::SweetTvProvider;
use provider_youtube::YouTubeProvider;
use ui_screen_tv::TvScreenHost;
use userstate::MemUserState;
use vault::MemVault;

mod live;

pub use live::{
    run_audio_smoke_candidates, run_smoke, start_live_server, AppError, LiveRuntime, SmokeReport,
    ALSA_HDMI_CANDIDATES,
};

/// Hardware smoke-test targets selectable via `--smoke <target>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmokeTarget {
    AudioHdmi,
    AudioJack,
    DisplayHdmi,
    Compositor,
    HalCec,
    HalInput,
    HalWifi,
}

impl SmokeTarget {
    /// Parses a CLI smoke target slug.
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "audio-hdmi" => Ok(Self::AudioHdmi),
            "audio-jack" => Ok(Self::AudioJack),
            "display-hdmi" => Ok(Self::DisplayHdmi),
            "compositor" => Ok(Self::Compositor),
            "hal-cec" => Ok(Self::HalCec),
            "hal-input" => Ok(Self::HalInput),
            "hal-wifi" => Ok(Self::HalWifi),
            other => Err(format!("unknown smoke target: {other}")),
        }
    }

    /// Returns the canonical CLI slug for this target.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AudioHdmi => "audio-hdmi",
            Self::AudioJack => "audio-jack",
            Self::DisplayHdmi => "display-hdmi",
            Self::Compositor => "compositor",
            Self::HalCec => "hal-cec",
            Self::HalInput => "hal-input",
            Self::HalWifi => "hal-wifi",
        }
    }
}

/// Top-level execution mode parsed from CLI flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppMode {
    /// Offline simulator mode using `display-sim`, `provider-mock`, and in-memory stores.
    Sim,
    /// Live runtime mode binding the WebSocket transport and persisting under `data_dir`.
    Live {
        bind_addr: String,
        data_dir: PathBuf,
    },
    /// Targeted hardware smoke check.
    Smoke(SmokeTarget),
}

/// Parses CLI arguments into an [`AppMode`].
///
/// Supported invocations:
/// - `--sim`
/// - `--live <bind_addr> <data_dir>`
/// - `--smoke <audio-hdmi|audio-jack|display-hdmi|compositor|hal-cec|hal-input|hal-wifi>`
pub fn parse_args(args: &[&str]) -> Result<AppMode, String> {
    match args {
        ["--sim"] => Ok(AppMode::Sim),
        ["--live", bind_addr, data_dir] => {
            if bind_addr.trim().is_empty() {
                return Err("bind_addr after --live must not be empty".to_owned());
            }
            if data_dir.trim().is_empty() {
                return Err("data_dir after --live must not be empty".to_owned());
            }
            Ok(AppMode::Live {
                bind_addr: (*bind_addr).to_owned(),
                data_dir: PathBuf::from(data_dir),
            })
        }
        ["--live"] => Err("missing bind_addr and data_dir after --live".to_owned()),
        ["--live", _] => Err("missing data_dir after --live <bind_addr>".to_owned()),
        ["--smoke", target] => SmokeTarget::parse(target).map(AppMode::Smoke),
        ["--smoke"] => Err("missing target after --smoke".to_owned()),
        [] => Err("expected --sim, --live <bind_addr> <data_dir>, or --smoke <target>".to_owned()),
        [flag, ..] => Err(format!("invalid CLI arguments starting with {flag}")),
    }
}

/// Shared wrapper allowing [`Compositor`] and [`SimApp::display`] to share one
/// [`SimDisplayOutput`] framebuffer.
#[derive(Clone)]
pub struct SharedSimDisplay(Arc<SimDisplayOutput>);

impl DisplayOutput for SharedSimDisplay {
    fn viewport(&self) -> ViewportSpec {
        self.0.viewport()
    }

    fn present_frame(
        &self,
        epoch: u64,
        mode: CompositorMode,
        dirty_rects: &[RectU32],
        interop: Option<&VideoInteropToken>,
    ) -> Result<(), SurfaceError> {
        self.0.present_frame(epoch, mode, dirty_rects, interop)
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        self.0.handle_context_reset(new_epoch)
    }
}

/// Empty in-memory [`AssetLookupPort`] for offline simulator mode.
#[derive(Debug, Default)]
pub struct EmptyAssetLookup;

impl AssetLookupPort for EmptyAssetLookup {
    fn lookup_asset(
        &self,
        _id: &AssetId,
        _variant: AssetVariant,
    ) -> Result<Option<Bytes>, DataError> {
        Ok(None)
    }
}

/// Null audio output sink used in offline simulator mode.
#[derive(Debug, Default)]
pub struct SimAudioOutput;

impl AudioOutput for SimAudioOutput {
    fn route(&self) -> AudioRoute {
        AudioRoute {
            kind: AudioOutputKind::Null,
            device_id: DeviceId("sim-null".to_owned()),
            label: "Simulator Null Audio".to_owned(),
        }
    }

    fn is_available(&self) -> bool {
        true
    }

    fn open(&mut self) -> Result<(), AudioError> {
        Ok(())
    }

    fn set_volume(&mut self, _volume: u8) -> Result<(), AudioError> {
        Ok(())
    }

    fn set_muted(&mut self, _muted: bool) -> Result<(), AudioError> {
        Ok(())
    }
}

/// In-memory [`DevicePorts`] implementation wired into [`DeviceService`] for `--sim`.
#[derive(Debug, Default)]
pub struct SimDevicePorts {
    volume_pct: Mutex<u8>,
    muted: Mutex<bool>,
}

impl DevicePorts for SimDevicePorts {
    fn apply_volume(&self, level_pct: u8) -> Result<(), DeviceError> {
        let mut vol = self.volume_pct.lock().unwrap_or_else(|e| e.into_inner());
        *vol = level_pct;
        Ok(())
    }

    fn apply_mute(&self, muted: bool) -> Result<(), DeviceError> {
        let mut state = self.muted.lock().unwrap_or_else(|e| e.into_inner());
        *state = muted;
        Ok(())
    }

    fn select_audio_route(&self, device_id: &str) -> Result<AudioRouteInfo, DeviceError> {
        Ok(AudioRouteInfo {
            kind: AudioRouteKind::Hdmi,
            device_id: device_id.to_owned(),
            label: format!("Simulated ({device_id})"),
        })
    }

    fn network_status(&self) -> Result<NetworkSnapshot, DeviceError> {
        Ok(NetworkSnapshot::default())
    }
}

/// Data bundle type assembled for offline simulator mode.
pub type SimDataBundle = DataBundle<MemCatalog, MemUserState, MemVault, EmptyAssetLookup>;

/// OS runtime type assembled for offline simulator mode.
pub type SimOsRuntime =
    OsRuntime<SharedSimDisplay, FakeMpvDriver, FakeCecInput, FakeEvdevInput, FakeWifiStatus>;

/// Catalog backend adapter bridging [`SimDataBundle`] into [`CatalogBackend`].
pub struct SimCatalogBackend {
    data: Arc<SimDataBundle>,
}

impl CatalogBackend for SimCatalogBackend {
    fn browse_sections(
        &self,
        provider: &ProviderId,
        scope: &str,
    ) -> Result<Vec<CatalogSection>, DataError> {
        let items = self.data.list_items(provider, scope)?;
        if items.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![CatalogSection {
            id: scope.to_owned(),
            title: scope.to_owned(),
            items,
        }])
    }

    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>, DataError> {
        Ok(self
            .data
            .search(query, limit)?
            .into_iter()
            .map(|hit| SearchResult {
                id: hit.id,
                title: hit.title,
                score: hit.score,
            })
            .collect())
    }

    fn list_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError> {
        self.data.list_epg(provider, channel_id, day_utc)
    }
}

/// Kernel type assembled for offline simulator mode.
pub type SimKernel =
    Kernel<SimDevicePorts, SimCatalogBackend, FakeClock, SimOsRuntime, Arc<SimDataBundle>>;

/// Offline HTTP transport returning a transport error for live requests in `--sim`.
#[derive(Debug, Default)]
pub struct OfflineHttpTransport;

impl HttpTransport for OfflineHttpTransport {
    fn send(&self, _request: HttpRequest) -> Result<HttpResponse, HttpError> {
        Err(HttpError::Transport {
            message: "offline simulator has no HTTP transport".to_owned(),
        })
    }
}

/// No-op [`OsCommandPort`] used by [`EffectExecutor`] in offline simulator mode.
#[derive(Debug, Default)]
pub struct SimOsCommandPort;

impl OsCommandPort for SimOsCommandPort {
    fn play(&self, _spec: PlaySpec) -> Result<(), PortError> {
        Ok(())
    }

    fn stop(&self, _expected_gen: u64) -> Result<(), PortError> {
        Ok(())
    }

    fn pause(&self, _expected_gen: u64) -> Result<(), PortError> {
        Ok(())
    }

    fn resume(&self, _expected_gen: u64) -> Result<(), PortError> {
        Ok(())
    }

    fn seek(&self, _expected_gen: u64, _position_sec: u64) -> Result<(), PortError> {
        Ok(())
    }
}

/// Offline [`StreamResolver`] returning `NotFound` for unresolved media IDs.
#[derive(Debug, Default)]
pub struct SimStreamResolver;

impl StreamResolver for SimStreamResolver {
    fn resolve(
        &self,
        media_id: &str,
        _cancel: &AtomicBool,
    ) -> Result<ResolvedStream, ProviderError> {
        Err(ProviderError::NotFound {
            resource: media_id.to_owned(),
        })
    }
}

/// Composed offline simulator application owning the kernel, playback effect
/// executor, UI screen host, and shared headless RGBA8 display output.
pub struct SimApp {
    kernel: SimKernel,
    effects: EffectExecutor<SimOsCommandPort, SimStreamResolver>,
    screens: TvScreenHost,
    display: Arc<SimDisplayOutput>,
}

impl SimApp {
    /// Returns a shared reference to the assembled [`SimKernel`].
    pub fn kernel(&self) -> &SimKernel {
        &self.kernel
    }

    /// Returns a mutable reference to the assembled [`SimKernel`].
    pub fn kernel_mut(&mut self) -> &mut SimKernel {
        &mut self.kernel
    }

    /// Returns a shared reference to the playback [`EffectExecutor`].
    pub fn effects(&self) -> &EffectExecutor<SimOsCommandPort, SimStreamResolver> {
        &self.effects
    }

    /// Returns a mutable reference to the playback [`EffectExecutor`].
    pub fn effects_mut(&mut self) -> &mut EffectExecutor<SimOsCommandPort, SimStreamResolver> {
        &mut self.effects
    }

    /// Returns a reference to the [`TvScreenHost`].
    pub fn screens(&self) -> &TvScreenHost {
        &self.screens
    }

    /// Returns a reference to the headless [`SimDisplayOutput`].
    pub fn display(&self) -> &SimDisplayOutput {
        &self.display
    }

    /// Idempotently shuts down the application kernel.
    pub fn shutdown(&mut self) {
        self.kernel.shutdown();
    }
}

/// Constructs a fully wired offline [`SimApp`] spanning all five V2 layers.
pub fn build_sim_app() -> SimApp {
    let display = Arc::new(SimDisplayOutput::new());
    let viewport = display.viewport();
    let screens = TvScreenHost::new(viewport);

    let compositor = Compositor::new(SharedSimDisplay(Arc::clone(&display)));
    let audio = AudioRouter::new(vec![Box::new(SimAudioOutput)]);
    let player = MpvPlayer::new(FakeMpvDriver::new());
    let cec = FakeCecInput::new();
    let input = FakeEvdevInput::new();
    let wifi = FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None });
    let os_runtime = OsRuntime::new(compositor, audio, player, cec, input, wifi);

    let data = Arc::new(DataBundle::new(
        MemCatalog::new(),
        MemUserState::new(),
        MemVault::new(),
        EmptyAssetLookup,
        ["mock".to_owned(), "sweettv".to_owned(), "youtube".to_owned()],
    ));

    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(MockProvider::default_fixture()));
    let sweettv_http = HostScopedHttp::new(
        OfflineHttpTransport,
        HostPolicy::from_allowed_hosts(["api.sweet.tv", "*.sweet.tv"]),
    );
    providers.register(Arc::new(SweetTvProvider::new(
        sweettv_http,
        "https://api.sweet.tv",
    )));
    providers.register(Arc::new(YouTubeProvider::new(OfflineHttpTransport)));

    let initial_route = AudioRouteInfo {
        kind: AudioRouteKind::Hdmi,
        device_id: "sim-hdmi".to_owned(),
        label: "Simulated HDMI".to_owned(),
    };
    let eventbus = EventBus::new();
    let playback = PlaybackService::new(eventbus.clone());
    let device = DeviceService::new(SimDevicePorts::default(), initial_route);
    let catalog = CatalogService::new(
        SimCatalogBackend {
            data: Arc::clone(&data),
        },
        FakeClock::new(0, 0),
    );
    let router = KernelRouter::new(playback, device, catalog, eventbus);
    let kernel = KernelBuilder::new(router, os_runtime, data, providers)
        .with_transport(InProcTransport::new())
        .build();

    let (router_tx, _router_rx) = mpsc::channel();
    let effects = EffectExecutor::new(
        Arc::new(SimOsCommandPort),
        Arc::new(SimStreamResolver),
        router_tx,
    );

    SimApp {
        kernel,
        effects,
        screens,
        display,
    }
}

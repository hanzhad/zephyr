//! Regression tests for `kernel` (`KernelBuilder` EventBus wiring).

use display::CompositorMode;
use audio::{AudioOutput, AudioRouter};
use bytes::Bytes;
use catalog::MemCatalog;
use compositor::Compositor;
use contracts::common::{AssetId, AssetVariant, DeviceId, RectU32};
use contracts::data::{AssetLookupPort, DataError};
use contracts::display::{SurfaceError, ViewportSpec};
use contracts::kernel::{AudioControlCmd, ClientCommand, CoreEvent};
use contracts::os::{AudioError, AudioOutputKind, AudioRoute};
use contracts::provider::{EpgEntry, ProviderId};
use data_bundle::DataBundle;
use display::{DisplayOutput, VideoInteropToken};
use hal_cec::FakeCecInput;
use hal_input::FakeEvdevInput;
use hal_wifi::{FakeWifiStatus, NetworkStatus};
use kernel::{KernelBuilder, KernelIngressPort};
use kernel_catalog::{CatalogBackend, CatalogSection, CatalogService, SearchResult};
use kernel_device::{
    AudioRouteInfo, AudioRouteKind, DeviceError, DevicePorts, DeviceService, NetworkSnapshot,
};
use kernel_eventbus::EventBus;
use kernel_playback::PlaybackService;
use kernel_ports::fake::FakeClock;
use kernel_router::KernelRouter;
use os_runtime::OsRuntime;
use player_mpv::{FakeMpvDriver, MpvPlayer};
use provider_registry::ProviderRegistry;
use search::MemSearchIndex;
use userstate::MemUserState;
use vault::MemVault;

#[derive(Clone)]
struct FakeDisplayOutput {
    viewport: ViewportSpec,
}

impl DisplayOutput for FakeDisplayOutput {
    fn viewport(&self) -> ViewportSpec {
        self.viewport
    }

    fn present_frame(&self, _epoch: u64, _mode: CompositorMode, _dirty_rects: &[RectU32], _interop: Option<&VideoInteropToken>) -> Result<(), SurfaceError> {
        Ok(())
    }

    fn handle_context_reset(&self, new_epoch: u64) -> ViewportSpec {
        ViewportSpec {
            surface_epoch: new_epoch,
            ..self.viewport
        }
    }
}

struct FakeAudioOutput {
    route: AudioRoute,
}

impl AudioOutput for FakeAudioOutput {
    fn route(&self) -> AudioRoute {
        self.route.clone()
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

struct EmptyAssetLookup;

impl AssetLookupPort for EmptyAssetLookup {
    fn lookup_asset(
        &self,
        _id: &AssetId,
        _variant: AssetVariant,
    ) -> Result<Option<Bytes>, DataError> {
        Ok(None)
    }
}

#[derive(Clone, Default)]
struct FakeDevicePorts;

impl DevicePorts for FakeDevicePorts {
    fn apply_volume(&self, _level_pct: u8) -> Result<(), DeviceError> {
        Ok(())
    }

    fn apply_mute(&self, _muted: bool) -> Result<(), DeviceError> {
        Ok(())
    }

    fn select_audio_route(&self, device_id: &str) -> Result<AudioRouteInfo, DeviceError> {
        Ok(AudioRouteInfo {
            kind: AudioRouteKind::Hdmi,
            device_id: device_id.to_owned(),
            label: format!("Route {device_id}"),
        })
    }

    fn network_status(&self) -> Result<NetworkSnapshot, DeviceError> {
        Ok(NetworkSnapshot {
            connected: true,
            interface: Some("lo".to_owned()),
            ssid: None,
            signal_dbm: None,
        })
    }
}

#[derive(Clone, Default)]
struct FakeCatalogBackend;

impl CatalogBackend for FakeCatalogBackend {
    fn browse_sections(
        &self,
        _provider: &ProviderId,
        _scope: &str,
    ) -> Result<Vec<CatalogSection>, DataError> {
        Ok(Vec::new())
    }

    fn search(&self, _query: &str, _limit: usize) -> Result<Vec<SearchResult>, DataError> {
        Ok(Vec::new())
    }

    fn list_epg(
        &self,
        _provider: &ProviderId,
        _channel_id: &str,
        _day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError> {
        Ok(Vec::new())
    }
}

#[test]
fn build_without_with_eventbus_shares_router_eventbus() {
    let eventbus = EventBus::new();
    let initial_route = AudioRouteInfo {
        kind: AudioRouteKind::Hdmi,
        device_id: "hdmi0".to_owned(),
        label: "HDMI 0".to_owned(),
    };
    let playback = PlaybackService::new(eventbus.clone());
    let device = DeviceService::new(FakeDevicePorts, initial_route);
    let catalog = CatalogService::new(FakeCatalogBackend, FakeClock::new(1_700_000_000_000, 0));
    let router = KernelRouter::new(playback, device, catalog, eventbus);

    let compositor = Compositor::new(FakeDisplayOutput {
        viewport: ViewportSpec {
            width: 1920,
            height: 1080,
            surface_epoch: 1,
        },
    });
    let mut audio = AudioRouter::new(vec![Box::new(FakeAudioOutput {
        route: AudioRoute {
            kind: AudioOutputKind::Hdmi,
            device_id: DeviceId("hdmi0".to_owned()),
            label: "hdmi0".to_owned(),
        },
    })]);
    audio.select_best().expect("fake hdmi audio should open");
    let os_runtime = OsRuntime::new(
        compositor,
        audio,
        MpvPlayer::new(FakeMpvDriver::new()),
        FakeCecInput::with_raw_events(std::iter::empty::<u8>()),
        FakeEvdevInput::with_raw_codes(std::iter::empty::<u16>()),
        FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None }),
    );
    let data_bundle = DataBundle::new(
        MemCatalog::new(),
        MemUserState::new(),
        MemVault::new(),
        EmptyAssetLookup,
        MemSearchIndex::new(),
        vec!["provider-alpha".to_owned()],
    );
    let providers = ProviderRegistry::new();

    let mut kernel = KernelBuilder::new(router, os_runtime, data_bundle, providers).build();
    let sub = kernel.subscribe();

    kernel
        .submit_command(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
            level_pct: 50,
        }))
        .expect("submit should succeed");
    kernel.drain_all().expect("drain should succeed");

    match sub.try_recv() {
        Some(CoreEvent::AudioState { snapshot, .. }) => {
            assert_eq!(snapshot.volume_pct, 50);
        }
        other => panic!("expected Some(CoreEvent::AudioState {{ .. }}), got {other:?}"),
    }
}
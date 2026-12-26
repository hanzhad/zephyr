//! Acceptance tests for Wave 1D `kernel` (`KernelBuilder` + `KernelIngressPort`).
//!
//! Offline only: pure constructor-injected fake/in-memory ports, zero concrete
//! HAL/SQLite/reqwest dependencies, zero `#[ignore]` markers.

use display::CompositorMode;
use std::sync::{Arc, Mutex};

use audio::{AudioOutput, AudioRouter};
use bytes::Bytes;
use catalog::MemCatalog;
use compositor::Compositor;
use contracts::common::{AssetId, AssetVariant, DeviceId, KeyCode, PlaybackGen, RectU32};
use contracts::data::{AssetLookupPort, DataError};
use contracts::display::{SurfaceError, ViewportSpec};
use contracts::kernel::{
    AudioControlCmd, ClientCommand, CoreEvent, PlaybackPhase, KERNEL_PROTOCOL_VERSION,
};
use contracts::os::{AudioError, AudioOutputKind, AudioRoute};
use contracts::provider::{EpgEntry, ProviderId};
use data_bundle::DataBundle;
use display::{DisplayOutput, VideoInteropToken};
use hal_cec::FakeCecInput;
use hal_input::FakeEvdevInput;
use hal_wifi::{FakeWifiStatus, NetworkStatus};
use kernel::{Kernel, KernelBuilder, KernelError, KernelIngressPort};
use kernel_catalog::{CatalogBackend, CatalogSection, CatalogService, SearchResult};
use kernel_device::{
    AudioRouteInfo, AudioRouteKind, DeviceError, DevicePorts, DeviceService, NetworkSnapshot,
};
use kernel_eventbus::EventBus;
use kernel_playback::PlaybackService;
use kernel_ports::fake::FakeClock;
use kernel_ports::{CommandSink, PortError};
use kernel_router::{KernelRouter, Lane};
use kernel_transport_inproc::InProcTransport;
use kernel_transport_ws::{encode_command_frame, FrameError, MAX_FRAME_BYTES};
use os_runtime::OsRuntime;
use player_mpv::{FakeMpvDriver, MpvPlayer};
use provider_registry::ProviderRegistry;
use search::MemSearchIndex;
use userstate::MemUserState;
use vault::MemVault;

// --- Fake OS ports (zero hardware deps) ---

#[derive(Clone)]
struct FakeDisplayOutput {
    viewport: ViewportSpec,
}

impl FakeDisplayOutput {
    fn new(width: u32, height: u32, surface_epoch: u64) -> Self {
        Self {
            viewport: ViewportSpec {
                width,
                height,
                surface_epoch,
            },
        }
    }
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

impl FakeAudioOutput {
    fn new(kind: AudioOutputKind, id: &str) -> Self {
        Self {
            route: AudioRoute {
                kind,
                device_id: DeviceId(id.to_owned()),
                label: id.to_owned(),
            },
        }
    }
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

// --- Fake data ports (zero SQLite/disk deps) ---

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

// --- Fake kernel router ports (zero I/O) ---

#[derive(Clone, Default)]
struct FakeDevicePorts {
    volumes: Arc<Mutex<Vec<u8>>>,
    mutes: Arc<Mutex<Vec<bool>>>,
    selected_routes: Arc<Mutex<Vec<String>>>,
}

impl FakeDevicePorts {
    fn recorded_volumes(&self) -> Vec<u8> {
        self.volumes.lock().unwrap().clone()
    }

    fn recorded_mutes(&self) -> Vec<bool> {
        self.mutes.lock().unwrap().clone()
    }
}

impl DevicePorts for FakeDevicePorts {
    fn apply_volume(&self, level_pct: u8) -> Result<(), DeviceError> {
        self.volumes.lock().unwrap().push(level_pct);
        Ok(())
    }

    fn apply_mute(&self, muted: bool) -> Result<(), DeviceError> {
        self.mutes.lock().unwrap().push(muted);
        Ok(())
    }

    fn select_audio_route(&self, device_id: &str) -> Result<AudioRouteInfo, DeviceError> {
        self.selected_routes
            .lock()
            .unwrap()
            .push(device_id.to_owned());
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

type TestOsRuntime =
    OsRuntime<FakeDisplayOutput, FakeMpvDriver, FakeCecInput, FakeEvdevInput, FakeWifiStatus>;
type TestDataBundle = DataBundle<MemCatalog, MemUserState, MemVault, EmptyAssetLookup>;
type TestRouter = KernelRouter<FakeDevicePorts, FakeCatalogBackend, FakeClock>;
type TestKernel = Kernel<FakeDevicePorts, FakeCatalogBackend, FakeClock, TestOsRuntime, TestDataBundle>;

fn build_test_kernel() -> (TestKernel, FakeDevicePorts, EventBus) {
    let eventbus = EventBus::new();
    let device_ports = FakeDevicePorts::default();
    let initial_route = AudioRouteInfo {
        kind: AudioRouteKind::Hdmi,
        device_id: "hdmi0".to_owned(),
        label: "HDMI 0".to_owned(),
    };
    let playback = PlaybackService::new(eventbus.clone());
    let device = DeviceService::new(device_ports.clone(), initial_route);
    let catalog = CatalogService::new(FakeCatalogBackend, FakeClock::new(1_700_000_000_000, 0));
    let router: TestRouter = KernelRouter::new(playback, device, catalog, eventbus.clone());

    let compositor = Compositor::new(FakeDisplayOutput::new(1920, 1080, 1));
    let mut audio = AudioRouter::new(vec![Box::new(FakeAudioOutput::new(
        AudioOutputKind::Hdmi,
        "hdmi0",
    ))]);
    audio.select_best().expect("fake hdmi audio should open");
    let player = MpvPlayer::new(FakeMpvDriver::new());
    let cec = FakeCecInput::with_raw_events(std::iter::empty::<u8>());
    let input = FakeEvdevInput::with_raw_codes(std::iter::empty::<u16>());
    let wifi = FakeWifiStatus::new(NetworkStatus::Disconnected { interface: None });
    let os_runtime = OsRuntime::new(compositor, audio, player, cec, input, wifi);

    let data_bundle = DataBundle::new(
        MemCatalog::new(),
        MemUserState::new(),
        MemVault::new(),
        EmptyAssetLookup,
        MemSearchIndex::new(),
        vec!["provider-alpha".to_owned()],
    );

    let providers = ProviderRegistry::new();
    let transport = InProcTransport::new();

    let kernel = KernelBuilder::new(router, os_runtime, data_bundle, providers)
        .with_eventbus(eventbus.clone())
        .with_transport(transport)
        .build();

    (kernel, device_ports, eventbus)
}

#[test]
fn builder_wires_all_phase1_components_via_di_without_concrete_deps() {
    let (kernel, _device_ports, eventbus) = build_test_kernel();

    assert!(!kernel.is_shutdown());
    assert!(kernel.providers().list_ids().is_empty());
    assert!(kernel.data_bundle().is_scope_allowed("provider-alpha"));
    assert!(!kernel.data_bundle().is_scope_allowed("provider-denied"));
    assert_eq!(kernel.transport().protocol().version, KERNEL_PROTOCOL_VERSION);
    assert_eq!(eventbus.subscriber_count(), 0);

    let _sub = kernel.subscribe();
    assert_eq!(eventbus.subscriber_count(), 1);
}

#[test]
fn ingress_accepts_inproc_command_and_publishes_event_on_eventbus() {
    let (mut kernel, _device_ports, _eventbus) = build_test_kernel();
    let sub = kernel.subscribe();

    let sink = kernel.transport().command_sink();
    sink.send_command(ClientCommand::Play {
        media_id: "movie-42".to_owned(),
        gen: PlaybackGen(1),
    })
    .expect("inproc sink send should succeed");

    let lane = kernel
        .ingest_one_inproc()
        .expect("ingesting queued inproc command should succeed");
    assert_eq!(lane, Lane::Slow);

    kernel.drain_all().expect("drain should succeed");

    let event = sub.try_recv().expect("playback event should be published");
    match event {
        CoreEvent::PlaybackState {
            state_rev,
            snapshot,
        } => {
            assert_eq!(state_rev, 1);
            assert_eq!(snapshot.phase, PlaybackPhase::Resolving);
            assert_eq!(snapshot.gen, PlaybackGen(1));
            assert_eq!(snapshot.media_id.as_deref(), Some("movie-42"));
        }
        other => panic!("expected PlaybackState event, got {other:?}"),
    }
    assert!(sub.try_recv().is_none());
}

#[test]
fn ingress_accepts_framed_ws_json_command_and_routes_to_eventbus() {
    let (mut kernel, device_ports, _eventbus) = build_test_kernel();
    let sub = kernel.subscribe();

    let cmd = ClientCommand::AudioControl(AudioControlCmd::SetVolume { level_pct: 65 });
    let raw = encode_command_frame(&cmd).expect("encoding v1 command frame should succeed");

    let lane = kernel
        .submit_ws_frame(&raw)
        .expect("valid v1 WS frame should be accepted");
    assert_eq!(lane, Lane::Fast);

    kernel.drain_all().expect("drain should succeed");

    assert_eq!(device_ports.recorded_volumes(), vec![65]);
    match sub.try_recv().expect("audio event should be published") {
        CoreEvent::AudioState {
            state_rev,
            snapshot,
        } => {
            assert_eq!(state_rev, 1);
            assert_eq!(snapshot.volume_pct, 65);
            assert!(!snapshot.muted);
        }
        other => panic!("expected AudioState event, got {other:?}"),
    }
}

#[test]
fn ingress_rejects_malformed_version_mismatch_and_oversized_ws_frames() {
    let (mut kernel, _device_ports, _eventbus) = build_test_kernel();

    assert_eq!(
        kernel.submit_ws_frame("{not-json"),
        Err(KernelError::Frame(FrameError::MalformedJson))
    );

    let v2_frame = r#"{"protocol":{"version":2},"payload":{"Resync":{"since_rev":0}}}"#;
    assert_eq!(
        kernel.submit_ws_frame(v2_frame),
        Err(KernelError::Frame(FrameError::VersionMismatch {
            expected: KERNEL_PROTOCOL_VERSION,
            actual: 2,
        }))
    );

    let oversized = " ".repeat(MAX_FRAME_BYTES + 1);
    assert_eq!(
        kernel.submit_ws_frame(&oversized),
        Err(KernelError::Frame(FrameError::PayloadTooLarge {
            actual: MAX_FRAME_BYTES + 1,
            max: MAX_FRAME_BYTES,
        }))
    );
}

#[test]
fn fast_lane_preempts_slow_commands_for_back_and_volume() {
    let (mut kernel, device_ports, _eventbus) = build_test_kernel();
    let sub = kernel.subscribe();

    assert_eq!(
        kernel
            .submit_command(ClientCommand::Play {
                media_id: "slow-movie".to_owned(),
                gen: PlaybackGen(1),
            })
            .expect("play should enqueue"),
        Lane::Slow
    );
    assert_eq!(
        kernel
            .submit_command(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
                level_pct: 40,
            }))
            .expect("volume should enqueue"),
        Lane::Fast
    );
    assert_eq!(
        kernel
            .submit_command(ClientCommand::HardwareKey(KeyCode::Back))
            .expect("back should enqueue"),
        Lane::Fast
    );

    kernel.drain_all().expect("drain should succeed");

    assert_eq!(device_ports.recorded_volumes(), vec![40]);

    let first = sub.try_recv().expect("first event");
    let second = sub.try_recv().expect("second event");
    let third = sub.try_recv().expect("third event");

    assert!(
        matches!(first, CoreEvent::AudioState { ref snapshot, .. } if snapshot.volume_pct == 40),
        "volume fast-lane command must drain first, got {first:?}"
    );
    assert!(
        matches!(second, CoreEvent::HardwareKey(KeyCode::Back)),
        "back fast-lane command must drain second, got {second:?}"
    );
    assert!(
        matches!(third, CoreEvent::PlaybackState { ref snapshot, .. } if snapshot.phase == PlaybackPhase::Resolving),
        "slow play command must drain last, got {third:?}"
    );
    assert!(sub.try_recv().is_none());
}

#[test]
fn shutdown_closes_transport_and_rejects_further_ingress_idempotently() {
    let (mut kernel, device_ports, _eventbus) = build_test_kernel();
    let sink = kernel.transport().command_sink();

    kernel.shutdown();
    assert!(kernel.is_shutdown());
    // Idempotent second shutdown must not panic.
    kernel.shutdown();
    assert!(kernel.is_shutdown());

    assert_eq!(
        sink.send_command(ClientCommand::Resync { since_rev: 0 }),
        Err(PortError::Closed)
    );
    assert_eq!(
        kernel.ingest_one_inproc(),
        Err(KernelError::Port(PortError::Closed))
    );
    assert_eq!(
        kernel.submit_command(ClientCommand::AudioControl(AudioControlCmd::SetMute {
            muted: true,
        })),
        Err(KernelError::Port(PortError::Closed))
    );

    let mute_frame = encode_command_frame(&ClientCommand::AudioControl(AudioControlCmd::SetMute {
        muted: true,
    }))
    .expect("encoding mute frame should succeed");
    assert_eq!(
        kernel.submit_ws_frame(&mute_frame),
        Err(KernelError::Port(PortError::Closed))
    );
    assert!(device_ports.recorded_mutes().is_empty());
}

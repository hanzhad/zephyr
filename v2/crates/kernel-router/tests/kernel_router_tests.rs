//! Acceptance tests for the pure dual-lane `kernel-router` command bus and router.
//!
//! Offline only: zero I/O, zero async runtime, zero `#[ignore]`.

use std::sync::{Arc, Mutex};

use contracts::common::{DeviceId, KeyCode, PlaybackGen};
use contracts::data::DataError;
use contracts::kernel::{AudioControlCmd, ClientCommand, CoreEvent, PlaybackPhase};
use contracts::provider::{DrmScheme, EpgEntry, MediaItem, MediaKind, ProviderId};
use kernel_catalog::{CatalogBackend, CatalogError, CatalogSection, CatalogService, SearchResult};
use kernel_device::{
    AudioRouteInfo, AudioRouteKind, DeviceError, DevicePorts, DeviceService, NetworkSnapshot,
};
use kernel_eventbus::EventBus;
use kernel_playback::PlaybackService;
use kernel_ports::fake::FakeClock;
use kernel_ports::PortError;
use kernel_router::{
    classify_lane, CatalogRequest, CatalogResponse, CommandBus, KernelRouter, Lane, RouterCommand,
    RouterError,
};

#[derive(Clone, Default)]
struct FakeDevicePorts {
    volumes: Arc<Mutex<Vec<u8>>>,
    mutes: Arc<Mutex<Vec<bool>>>,
    selected_routes: Arc<Mutex<Vec<String>>>,
    fail_volume: Arc<Mutex<Option<DeviceError>>>,
}

impl FakeDevicePorts {
    fn new() -> Self {
        Self::default()
    }

    fn set_volume_error(&self, err: DeviceError) {
        *self.fail_volume.lock().unwrap() = Some(err);
    }

    fn recorded_volumes(&self) -> Vec<u8> {
        self.volumes.lock().unwrap().clone()
    }

    fn recorded_mutes(&self) -> Vec<bool> {
        self.mutes.lock().unwrap().clone()
    }

    fn recorded_routes(&self) -> Vec<String> {
        self.selected_routes.lock().unwrap().clone()
    }
}

impl DevicePorts for FakeDevicePorts {
    fn apply_volume(&self, level_pct: u8) -> Result<(), DeviceError> {
        if let Some(err) = self.fail_volume.lock().unwrap().clone() {
            return Err(err);
        }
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
            kind: AudioRouteKind::Bluetooth,
            device_id: device_id.to_owned(),
            label: format!("Route {device_id}"),
        })
    }

    fn network_status(&self) -> Result<NetworkSnapshot, DeviceError> {
        Ok(NetworkSnapshot {
            connected: true,
            interface: Some("eth0".to_owned()),
            ssid: None,
            signal_dbm: None,
        })
    }
}

#[derive(Clone, Default)]
struct FakeCatalogBackend {
    fail_search: Arc<Mutex<Option<DataError>>>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl FakeCatalogBackend {
    fn new() -> Self {
        Self::default()
    }

    fn set_search_error(&self, err: DataError) {
        *self.fail_search.lock().unwrap() = Some(err);
    }

    fn recorded_calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl CatalogBackend for FakeCatalogBackend {
    fn browse_sections(
        &self,
        provider: &ProviderId,
        scope: &str,
    ) -> Result<Vec<CatalogSection>, DataError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("browse:{}:{scope}", provider.0));
        Ok(vec![CatalogSection {
            id: format!("{scope}-section"),
            title: "Featured".to_owned(),
            items: vec![MediaItem {
                id: "item-1".to_owned(),
                provider: provider.clone(),
                kind: MediaKind::Movie,
                title: "Signal".to_owned(),
                category: Some("Sci-Fi".to_owned()),
                poster_asset: None,
                duration_sec: Some(5400),
                drm_scheme: DrmScheme::None,
            }],
        }])
    }

    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>, DataError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("search:{query}:{limit}"));
        if let Some(err) = self.fail_search.lock().unwrap().clone() {
            return Err(err);
        }
        Ok(vec![SearchResult {
            id: "item-1".to_owned(),
            title: "Signal".to_owned(),
            score: 100,
        }])
    }

    fn list_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("epg:{}:{channel_id}:{day_utc}", provider.0));
        Ok(vec![EpgEntry {
            channel_id: channel_id.to_owned(),
            title: "Evening News".to_owned(),
            start_epoch_sec: 1_700_000_000,
            end_epoch_sec: 1_700_003_600,
            description: Some("Daily bulletin".to_owned()),
        }])
    }
}

fn initial_route() -> AudioRouteInfo {
    AudioRouteInfo {
        kind: AudioRouteKind::Hdmi,
        device_id: "hdmi-0".to_owned(),
        label: "HDMI".to_owned(),
    }
}

fn build_router(
    bus: CommandBus,
) -> (
    KernelRouter<FakeDevicePorts, FakeCatalogBackend, FakeClock>,
    FakeDevicePorts,
    FakeCatalogBackend,
    EventBus,
) {
    let eventbus = EventBus::new();
    let playback = PlaybackService::new(eventbus.clone());
    let dev_ports = FakeDevicePorts::new();
    let device = DeviceService::new(dev_ports.clone(), initial_route());
    let cat_backend = FakeCatalogBackend::new();
    let catalog = CatalogService::new(cat_backend.clone(), FakeClock::new(1_000, 1_000));
    let router = KernelRouter::with_bus(playback, device, catalog, eventbus.clone(), bus);
    (router, dev_ports, cat_backend, eventbus)
}

#[test]
fn classify_lane_assigns_back_and_audio_control_to_fast_lane() {
    assert_eq!(
        classify_lane(&RouterCommand::Client(ClientCommand::HardwareKey(
            KeyCode::Back
        ))),
        Lane::Fast
    );
    assert_eq!(
        classify_lane(&RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SetVolume { level_pct: 40 }
        ))),
        Lane::Fast
    );
    assert_eq!(
        classify_lane(&RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SetMute { muted: true }
        ))),
        Lane::Fast
    );
    assert_eq!(
        classify_lane(&RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SelectDevice {
                device_id: DeviceId("bt-1".to_owned()),
            }
        ))),
        Lane::Fast
    );

    assert_eq!(
        classify_lane(&RouterCommand::Client(ClientCommand::Play {
            media_id: "movie-1".to_owned(),
            gen: PlaybackGen(1),
        })),
        Lane::Slow
    );
    assert_eq!(
        classify_lane(&RouterCommand::StreamReady {
            gen: PlaybackGen(1),
        }),
        Lane::Slow
    );
    assert_eq!(
        classify_lane(&RouterCommand::Client(ClientCommand::HardwareKey(
            KeyCode::Select
        ))),
        Lane::Slow
    );
    assert_eq!(
        classify_lane(&RouterCommand::Catalog(CatalogRequest::Search {
            query: "signal".to_owned(),
            limit: 10,
        })),
        Lane::Slow
    );
}

#[test]
fn command_bus_drains_fast_lane_before_slow_lane_in_fifo_order() {
    let mut bus = CommandBus::new();

    bus.enqueue(RouterCommand::Catalog(CatalogRequest::Search {
        query: "first-slow".to_owned(),
        limit: 5,
    }))
    .unwrap();
    bus.enqueue(RouterCommand::Client(ClientCommand::Play {
        media_id: "movie-1".to_owned(),
        gen: PlaybackGen(1),
    }))
    .unwrap();

    bus.enqueue(RouterCommand::Client(ClientCommand::AudioControl(
        AudioControlCmd::SetVolume { level_pct: 30 },
    )))
    .unwrap();
    bus.enqueue(RouterCommand::Client(ClientCommand::AudioControl(
        AudioControlCmd::SetMute { muted: true },
    )))
    .unwrap();
    bus.enqueue(RouterCommand::Client(ClientCommand::HardwareKey(
        KeyCode::Back,
    )))
    .unwrap();

    assert_eq!(bus.fast_len(), 3);
    assert_eq!(bus.slow_len(), 2);

    assert_eq!(
        bus.dequeue(),
        Some((
            Lane::Fast,
            RouterCommand::Client(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
                level_pct: 30
            }))
        ))
    );
    assert_eq!(
        bus.dequeue(),
        Some((
            Lane::Fast,
            RouterCommand::Client(ClientCommand::AudioControl(AudioControlCmd::SetMute {
                muted: true
            }))
        ))
    );
    assert_eq!(
        bus.dequeue(),
        Some((
            Lane::Fast,
            RouterCommand::Client(ClientCommand::HardwareKey(KeyCode::Back))
        ))
    );
    assert_eq!(
        bus.dequeue(),
        Some((
            Lane::Slow,
            RouterCommand::Catalog(CatalogRequest::Search {
                query: "first-slow".to_owned(),
                limit: 5,
            })
        ))
    );
    assert_eq!(
        bus.dequeue(),
        Some((
            Lane::Slow,
            RouterCommand::Client(ClientCommand::Play {
                media_id: "movie-1".to_owned(),
                gen: PlaybackGen(1),
            })
        ))
    );
    assert_eq!(bus.dequeue(), None);
}

#[test]
fn saturated_slow_lane_never_blocks_fast_lane_commands() {
    let mut bus = CommandBus::with_capacities(4, 2);

    assert_eq!(
        bus.enqueue(RouterCommand::Catalog(CatalogRequest::Search {
            query: "q1".to_owned(),
            limit: 5,
        })),
        Ok(Lane::Slow)
    );
    assert_eq!(
        bus.enqueue(RouterCommand::Catalog(CatalogRequest::Search {
            query: "q2".to_owned(),
            limit: 5,
        })),
        Ok(Lane::Slow)
    );
    // Slow lane is now full.
    assert_eq!(
        bus.enqueue(RouterCommand::Catalog(CatalogRequest::Search {
            query: "q3".to_owned(),
            limit: 5,
        })),
        Err(PortError::Full)
    );

    // Fast control lane commands still enqueue and drain immediately.
    assert_eq!(
        bus.enqueue(RouterCommand::Client(ClientCommand::HardwareKey(
            KeyCode::Back
        ))),
        Ok(Lane::Fast)
    );
    assert_eq!(
        bus.enqueue(RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SetVolume { level_pct: 55 }
        ))),
        Ok(Lane::Fast)
    );
    assert_eq!(
        bus.enqueue(RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SetMute { muted: true }
        ))),
        Ok(Lane::Fast)
    );

    assert_eq!(bus.fast_len(), 3);
    assert_eq!(bus.slow_len(), 2);

    assert_eq!(
        bus.dequeue().map(|(lane, _)| lane),
        Some(Lane::Fast)
    );
    assert_eq!(
        bus.dequeue().map(|(lane, _)| lane),
        Some(Lane::Fast)
    );
    assert_eq!(
        bus.dequeue().map(|(lane, _)| lane),
        Some(Lane::Fast)
    );
    assert_eq!(bus.fast_len(), 0);
    assert_eq!(bus.slow_len(), 2);
}

#[test]
fn router_executes_fast_controls_ahead_of_queued_catalog_and_play_commands() {
    let (mut router, dev_ports, cat_backend, eventbus) = build_router(CommandBus::new());
    let sub = eventbus.subscribe();

    // Put playback into Playing first.
    router
        .submit(RouterCommand::Client(ClientCommand::Play {
            media_id: "movie-1".to_owned(),
            gen: PlaybackGen(1),
        }))
        .unwrap();
    router
        .submit(RouterCommand::StreamReady {
            gen: PlaybackGen(1),
        })
        .unwrap();
    router.drain_all().unwrap();
    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Playing);
    while sub.try_recv().is_some() {}

    // Queue slow catalog work first, then fast controls.
    router
        .submit(RouterCommand::Catalog(CatalogRequest::Search {
            query: "slow-query".to_owned(),
            limit: 5,
        }))
        .unwrap();
    router
        .submit(RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SetVolume { level_pct: 65 },
        )))
        .unwrap();
    router
        .submit(RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SetMute { muted: true },
        )))
        .unwrap();
    router
        .submit(RouterCommand::Client(ClientCommand::HardwareKey(
            KeyCode::Back,
        )))
        .unwrap();

    // Step 1: SetVolume runs before slow catalog search.
    assert_eq!(router.process_next().unwrap(), None);
    assert_eq!(dev_ports.recorded_volumes(), vec![65]);
    assert!(cat_backend.recorded_calls().is_empty());

    // Step 2: SetMute runs before slow catalog search.
    assert_eq!(router.process_next().unwrap(), None);
    assert_eq!(dev_ports.recorded_mutes(), vec![true]);
    assert!(cat_backend.recorded_calls().is_empty());

    // Step 3: Back preempts slow catalog search and resets playback to Idle.
    assert_eq!(router.process_next().unwrap(), None);
    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Idle);
    assert!(cat_backend.recorded_calls().is_empty());

    // Step 4: Only now does the slow catalog search execute.
    let resp = router.process_next().unwrap();
    assert!(matches!(resp, Some(CatalogResponse::SearchResults(_))));
    assert_eq!(cat_backend.recorded_calls(), vec!["search:slow-query:5"]);

    // Verify events were published to EventBus in execution order.
    let mut events = Vec::new();
    while let Some(ev) = sub.try_recv() {
        events.push(ev);
    }
    assert_eq!(events.len(), 3);
    assert!(matches!(
        &events[0],
        CoreEvent::AudioState { snapshot, .. } if snapshot.volume_pct == 65
    ));
    assert!(matches!(
        &events[1],
        CoreEvent::AudioState { snapshot, .. } if snapshot.muted
    ));
    assert!(matches!(
        &events[2],
        CoreEvent::PlaybackState { snapshot, .. } if snapshot.phase == PlaybackPhase::Idle
    ));
}

#[test]
fn router_routes_playback_lifecycle_and_publishes_events_offline() {
    let (mut router, _dev_ports, _cat_backend, eventbus) = build_router(CommandBus::new());
    let sub = eventbus.subscribe();

    router
        .submit(RouterCommand::Client(ClientCommand::Play {
            media_id: "movie-42".to_owned(),
            gen: PlaybackGen(1),
        }))
        .unwrap();
    router
        .submit(RouterCommand::StreamReady {
            gen: PlaybackGen(1),
        })
        .unwrap();
    router
        .submit(RouterCommand::Client(ClientCommand::Pause {
            expected_gen: PlaybackGen(1),
        }))
        .unwrap();
    router
        .submit(RouterCommand::Client(ClientCommand::Resume {
            expected_gen: PlaybackGen(1),
        }))
        .unwrap();
    router
        .submit(RouterCommand::Client(ClientCommand::Seek {
            expected_gen: PlaybackGen(1),
            position_sec: 120,
        }))
        .unwrap();
    router
        .submit(RouterCommand::Client(ClientCommand::Stop {
            expected_gen: PlaybackGen(1),
        }))
        .unwrap();

    let responses = router.drain_all().unwrap();
    assert!(responses.is_empty());
    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Idle);

    let mut phases = Vec::new();
    let mut positions = Vec::new();
    while let Some(ev) = sub.try_recv() {
        if let CoreEvent::PlaybackState { snapshot, .. } = ev {
            phases.push(snapshot.phase);
            positions.push(snapshot.position_sec);
        }
    }
    assert_eq!(
        phases,
        vec![
            PlaybackPhase::Resolving,
            PlaybackPhase::Playing,
            PlaybackPhase::Paused,
            PlaybackPhase::Playing,
            PlaybackPhase::Playing,
            PlaybackPhase::Idle,
        ]
    );
    assert_eq!(positions[4], 120);
}

#[test]
fn router_routes_device_audio_select_and_idle_back_event() {
    let (mut router, dev_ports, _cat_backend, eventbus) = build_router(CommandBus::new());
    let sub = eventbus.subscribe();

    router
        .submit(RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SelectDevice {
                device_id: DeviceId("bt-headphones".to_owned()),
            },
        )))
        .unwrap();
    router
        .submit(RouterCommand::Client(ClientCommand::HardwareKey(
            KeyCode::Back,
        )))
        .unwrap();

    router.drain_all().unwrap();

    assert_eq!(dev_ports.recorded_routes(), vec!["bt-headphones"]);
    assert_eq!(
        router.device().snapshot().active_route.device_id,
        "bt-headphones"
    );
    assert_eq!(
        router.device().snapshot().preferred_device_id.as_deref(),
        Some("bt-headphones")
    );

    let first = sub.try_recv().expect("expected audio state event");
    let second = sub.try_recv().expect("expected idle back hardware key");
    assert!(matches!(
        first,
        CoreEvent::AudioState { snapshot, .. } if snapshot.active_route.device_id.0 == "bt-headphones"
    ));
    assert_eq!(second, CoreEvent::HardwareKey(KeyCode::Back));
}

#[test]
fn router_routes_catalog_browse_search_and_epg_requests() {
    let (mut router, _dev_ports, cat_backend, _eventbus) = build_router(CommandBus::new());
    let provider = ProviderId("demo".to_owned());

    router
        .submit(RouterCommand::Catalog(CatalogRequest::Browse {
            provider: provider.clone(),
            scope: "movies".to_owned(),
        }))
        .unwrap();
    router
        .submit(RouterCommand::Catalog(CatalogRequest::Search {
            query: "signal".to_owned(),
            limit: 5,
        }))
        .unwrap();
    router
        .submit(RouterCommand::Catalog(CatalogRequest::LookupEpg {
            provider,
            channel_id: "ch-1".to_owned(),
            day_utc: "2026-12-26".to_owned(),
        }))
        .unwrap();

    let responses = router.drain_all().unwrap();
    assert_eq!(responses.len(), 3);
    assert!(matches!(&responses[0], CatalogResponse::Sections(s) if s.len() == 1));
    assert!(matches!(&responses[1], CatalogResponse::SearchResults(r) if r.len() == 1));
    assert!(matches!(&responses[2], CatalogResponse::Epg(e) if e.len() == 1));
    assert_eq!(
        cat_backend.recorded_calls(),
        vec![
            "browse:demo:movies",
            "search:signal:5",
            "epg:demo:ch-1:2026-12-26",
        ]
    );
}

#[test]
fn router_propagates_device_and_catalog_errors() {
    let (mut router, dev_ports, cat_backend, _eventbus) = build_router(CommandBus::new());

    dev_ports.set_volume_error(DeviceError::PortFailure {
        reason: "mixer offline".to_owned(),
    });
    router
        .submit(RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SetVolume { level_pct: 50 },
        )))
        .unwrap();
    assert_eq!(
        router.process_next(),
        Err(RouterError::Device(DeviceError::PortFailure {
            reason: "mixer offline".to_owned(),
        }))
    );

    cat_backend.set_search_error(DataError::Storage {
        message: "bad query".to_owned(),
    });
    router
        .submit(RouterCommand::Catalog(CatalogRequest::Search {
            query: "boom".to_owned(),
            limit: 5,
        }))
        .unwrap();
    assert_eq!(
        router.process_next(),
        Err(RouterError::Catalog(CatalogError::Data(
            DataError::Storage {
                message: "bad query".to_owned(),
            }
        )))
    );
}

use contracts::common::{KeyCode, PlaybackGen};
use contracts::data::DataError;
use contracts::kernel::{AudioControlCmd, ClientCommand, CoreEvent, PlaybackPhase};
use contracts::provider::{EpgEntry, ProviderId};
use kernel_catalog::{CatalogBackend, CatalogSection, CatalogService, SearchResult};
use kernel_device::{
    AudioRouteInfo, AudioRouteKind, DeviceError, DevicePorts, DeviceService, NetworkSnapshot,
};
use kernel_eventbus::EventBus;
use kernel_playback::PlaybackService;
use kernel_ports::fake::FakeClock;
use kernel_router::{KernelRouter, RouterCommand};

#[derive(Clone, Default)]
struct TestDevicePorts;

impl DevicePorts for TestDevicePorts {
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
            label: "HDMI".to_owned(),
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
struct TestCatalogBackend;

impl CatalogBackend for TestCatalogBackend {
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
fn shared_state_rev_is_strictly_monotonic_across_playback_and_audio_events() {
    let eventbus = EventBus::new();
    let sub = eventbus.subscribe();
    let playback = PlaybackService::new(eventbus.clone());
    let device = DeviceService::new(
        TestDevicePorts,
        AudioRouteInfo {
            kind: AudioRouteKind::Hdmi,
            device_id: "hdmi-0".to_owned(),
            label: "HDMI".to_owned(),
        },
    );
    let catalog = CatalogService::new(TestCatalogBackend, FakeClock::new(1_000, 1_000));
    let mut router = KernelRouter::new(playback, device, catalog, eventbus);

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

    router
        .submit(RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SetVolume { level_pct: 60 },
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
    router.drain_all().unwrap();

    let mut revs = Vec::new();
    while let Some(event) = sub.try_recv() {
        match event {
            CoreEvent::PlaybackState { state_rev, .. }
            | CoreEvent::AudioState { state_rev, .. } => revs.push(state_rev),
            _ => {}
        }
    }

    assert_eq!(revs, vec![1, 2, 3, 4, 5]);
    assert!(revs.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn seed_playback_preserves_gen_fence_when_idle() {
    let eventbus = EventBus::new();
    let sub = eventbus.subscribe();
    let mut playback = PlaybackService::new(eventbus.clone());
    playback
        .handle_command(ClientCommand::Play {
            media_id: "movie-5".to_owned(),
            gen: PlaybackGen(5),
        })
        .unwrap();
    playback
        .handle_command(ClientCommand::Stop {
            expected_gen: PlaybackGen(5),
        })
        .unwrap();
    while sub.try_recv().is_some() {}

    let device = DeviceService::new(
        TestDevicePorts,
        AudioRouteInfo {
            kind: AudioRouteKind::Hdmi,
            device_id: "hdmi-0".to_owned(),
            label: "HDMI".to_owned(),
        },
    );
    let catalog = CatalogService::new(TestCatalogBackend, FakeClock::new(1_000, 1_000));
    let mut router = KernelRouter::new(playback, device, catalog, eventbus);

    router
        .submit(RouterCommand::Client(ClientCommand::Play {
            media_id: "stale".to_owned(),
            gen: PlaybackGen(3),
        }))
        .unwrap();
    router.drain_all().unwrap();

    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(router.playback().snapshot().gen, PlaybackGen(5));
    assert!(sub.try_recv().is_none());
}

//! KA-1 test-writer acceptance tests for `kernel-router`.
//!
//! Covers:
//! - `RouterCommand::StreamFailed { gen, error }` generation fencing:
//!   stale generation dropped silently, current generation transitions to `Idle`
//!   and emits an error `CoreEvent::Toast`.
//! - `ClientCommand::Resync { since_rev }` replaying current `PlaybackState` and `AudioState`.
//! - `KeyCode::Back` routed on `Lane::Fast` ahead of queued slow-lane work.

use contracts::common::{KeyCode, PlaybackGen};
use contracts::data::DataError;
use contracts::kernel::{
    AudioControlCmd, ClientCommand, CoreEvent, PlaybackPhase, ToastKind,
};
use contracts::provider::{EpgEntry, ProviderId};
use kernel_catalog::{CatalogBackend, CatalogSection, CatalogService, SearchResult};
use kernel_device::{
    AudioRouteInfo, AudioRouteKind, DeviceError, DevicePorts, DeviceService, NetworkSnapshot,
};
use kernel_eventbus::EventBus;
use kernel_playback::PlaybackService;
use kernel_ports::fake::FakeClock;
use kernel_router::{
    classify_lane, CatalogRequest, CommandBus, KernelRouter, Lane, RouterCommand,
};

struct NoopDevicePorts;

impl DevicePorts for NoopDevicePorts {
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
            label: format!("HDMI {device_id}"),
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

struct NoopCatalogBackend;

impl CatalogBackend for NoopCatalogBackend {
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

fn build_router() -> (KernelRouter<NoopDevicePorts, NoopCatalogBackend, FakeClock>, EventBus) {
    let eventbus = EventBus::new();
    let playback = PlaybackService::new(eventbus.clone());
    let device = DeviceService::new(
        NoopDevicePorts,
        AudioRouteInfo {
            kind: AudioRouteKind::Hdmi,
            device_id: "hdmi-0".to_owned(),
            label: "HDMI".to_owned(),
        },
    );
    let catalog = CatalogService::new(NoopCatalogBackend, FakeClock::new(1_000, 0));
    let router = KernelRouter::with_bus(playback, device, catalog, eventbus.clone(), CommandBus::new());
    (router, eventbus)
}

#[test]
fn stream_failed_fences_stale_gen_and_handles_current_gen() {
    let (mut router, eventbus) = build_router();
    let sub = eventbus.subscribe();

    router
        .submit(RouterCommand::Client(ClientCommand::Play {
            media_id: "movie-10".to_owned(),
            gen: PlaybackGen(10),
        }))
        .unwrap();
    router.process_next().unwrap();
    while sub.try_recv().is_some() {}

    // Stale generation is silently dropped.
    router
        .submit(RouterCommand::StreamFailed {
            gen: PlaybackGen(9),
            error: "stale error".to_owned(),
        })
        .unwrap();
    router.process_next().unwrap();
    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Resolving);
    assert_eq!(router.playback().snapshot().gen, PlaybackGen(10));
    assert!(sub.try_recv().is_none());

    // Current generation transitions to Idle and emits Toast::Error.
    router
        .submit(RouterCommand::StreamFailed {
            gen: PlaybackGen(10),
            error: "stream lost".to_owned(),
        })
        .unwrap();
    router.process_next().unwrap();
    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(router.playback().snapshot().media_id, None);

    let mut emitted = Vec::new();
    while let Some(ev) = sub.try_recv() {
        emitted.push(ev);
    }
    assert!(emitted.iter().any(|ev| matches!(
        ev,
        CoreEvent::PlaybackState { snapshot, .. }
            if snapshot.phase == PlaybackPhase::Idle && snapshot.gen == PlaybackGen(10)
    )));
    assert!(emitted.iter().any(|ev| matches!(
        ev,
        CoreEvent::Toast { kind: ToastKind::Error, message }
            if message == "stream lost"
    )));
}

#[test]
fn resync_replays_current_playback_and_audio_state() {
    let (mut router, eventbus) = build_router();
    let sub = eventbus.subscribe();

    router
        .submit(RouterCommand::Client(ClientCommand::Play {
            media_id: "live-2".to_owned(),
            gen: PlaybackGen(2),
        }))
        .unwrap();
    router
        .submit(RouterCommand::StreamReady {
            gen: PlaybackGen(2),
        })
        .unwrap();
    router
        .submit(RouterCommand::Client(ClientCommand::AudioControl(
            AudioControlCmd::SetVolume { level_pct: 55 },
        )))
        .unwrap();
    router.drain_all().unwrap();
    while sub.try_recv().is_some() {}

    router
        .submit(RouterCommand::Client(ClientCommand::Resync {
            since_rev: 0,
        }))
        .unwrap();
    router.drain_all().unwrap();

    let first = sub.try_recv().expect("expected replayed PlaybackState");
    let second = sub.try_recv().expect("expected replayed AudioState");
    assert!(matches!(
        first,
        CoreEvent::PlaybackState { snapshot, .. }
            if snapshot.phase == PlaybackPhase::Playing
                && snapshot.gen == PlaybackGen(2)
                && snapshot.media_id.as_deref() == Some("live-2")
    ));
    assert!(matches!(
        second,
        CoreEvent::AudioState { snapshot, .. } if snapshot.volume_pct == 55
    ));
}

#[test]
fn back_key_is_routed_on_fast_lane_ahead_of_slow_commands() {
    let back = RouterCommand::Client(ClientCommand::HardwareKey(KeyCode::Back));
    assert_eq!(classify_lane(&back), Lane::Fast);

    let (mut router, eventbus) = build_router();
    let sub = eventbus.subscribe();

    router
        .submit(RouterCommand::Client(ClientCommand::Play {
            media_id: "movie-fast".to_owned(),
            gen: PlaybackGen(1),
        }))
        .unwrap();
    router.process_next().unwrap();
    while sub.try_recv().is_some() {}

    // Enqueue a slow catalog search first, then BACK.
    router
        .submit(RouterCommand::Catalog(CatalogRequest::Search {
            query: "slow".to_owned(),
            limit: 5,
        }))
        .unwrap();
    let lane = router.submit(back).unwrap();
    assert_eq!(lane, Lane::Fast);

    // First process_next must execute BACK and stop playback immediately.
    let resp = router.process_next().unwrap();
    assert!(resp.is_none());
    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Idle);
}

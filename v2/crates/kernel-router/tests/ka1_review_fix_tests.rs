//! Regression tests for PR #128 auto-review findings in `kernel-router`.
//!
//! Covers:
//! - `RouterCommand::Buffering { gen }` routing through `PlaybackService::on_buffering`
//!   with generation fencing and `PlaybackState` event forwarding.
//! - `seed_playback` preserving `snap.position_sec` when seeding a `Buffering` snapshot.

use contracts::common::PlaybackGen;
use contracts::data::DataError;
use contracts::kernel::{ClientCommand, CoreEvent, PlaybackPhase};
use contracts::provider::{EpgEntry, ProviderId};
use kernel_catalog::{CatalogBackend, CatalogSection, CatalogService, SearchResult};
use kernel_device::{
    AudioRouteInfo, AudioRouteKind, DeviceError, DevicePorts, DeviceService, NetworkSnapshot,
};
use kernel_eventbus::EventBus;
use kernel_playback::PlaybackService;
use kernel_ports::fake::FakeClock;
use kernel_router::{classify_lane, CommandBus, KernelRouter, Lane, RouterCommand};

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

fn build_router_with_playback(
    playback: PlaybackService<EventBus>,
    eventbus: EventBus,
) -> KernelRouter<NoopDevicePorts, NoopCatalogBackend, FakeClock> {
    let device = DeviceService::new(
        NoopDevicePorts,
        AudioRouteInfo {
            kind: AudioRouteKind::Hdmi,
            device_id: "hdmi-0".to_owned(),
            label: "HDMI".to_owned(),
        },
    );
    let catalog = CatalogService::new(NoopCatalogBackend, FakeClock::new(1_000, 0));
    KernelRouter::with_bus(playback, device, catalog, eventbus, CommandBus::new())
}

#[test]
fn router_buffering_command_fences_stale_gen_and_transitions_current_gen() {
    let eventbus = EventBus::new();
    let playback = PlaybackService::new(eventbus.clone());
    let mut router = build_router_with_playback(playback, eventbus.clone());
    let sub = eventbus.subscribe();

    let buffering_cmd = RouterCommand::Buffering {
        gen: PlaybackGen(5),
    };
    assert_eq!(classify_lane(&buffering_cmd), Lane::Slow);

    router
        .submit(RouterCommand::Client(ClientCommand::Play {
            media_id: "movie-5".to_owned(),
            gen: PlaybackGen(5),
        }))
        .unwrap();
    router
        .submit(RouterCommand::StreamReady {
            gen: PlaybackGen(5),
        })
        .unwrap();
    router.drain_all().unwrap();
    while sub.try_recv().is_some() {}

    // Stale generation is ignored silently.
    router
        .submit(RouterCommand::Buffering {
            gen: PlaybackGen(4),
        })
        .unwrap();
    router.process_next().unwrap();
    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Playing);
    assert!(sub.try_recv().is_none());

    // Current generation transitions to Buffering and forwards PlaybackState.
    router.submit(buffering_cmd).unwrap();
    router.process_next().unwrap();
    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Buffering);
    assert_eq!(router.playback().snapshot().gen, PlaybackGen(5));

    let ev = sub.try_recv().expect("expected forwarded PlaybackState");
    assert!(matches!(
        ev,
        CoreEvent::PlaybackState { snapshot, .. }
            if snapshot.phase == PlaybackPhase::Buffering && snapshot.gen == PlaybackGen(5)
    ));
}

#[test]
fn seed_playback_preserves_position_sec_for_buffering_phase() {
    let eventbus = EventBus::new();
    let mut playback = PlaybackService::new(eventbus.clone());

    playback
        .handle_command(ClientCommand::Play {
            media_id: "movie-30".to_owned(),
            gen: PlaybackGen(7),
        })
        .unwrap();
    playback.on_stream_ready(PlaybackGen(7)).unwrap();
    playback
        .handle_command(ClientCommand::Seek {
            expected_gen: PlaybackGen(7),
            position_sec: 30,
        })
        .unwrap();
    playback.on_buffering(PlaybackGen(7)).unwrap();
    assert_eq!(playback.snapshot().phase, PlaybackPhase::Buffering);
    assert_eq!(playback.snapshot().position_sec, 30);

    let router = build_router_with_playback(playback, eventbus);
    let snap = router.playback().snapshot();
    assert_eq!(snap.phase, PlaybackPhase::Buffering);
    assert_eq!(snap.gen, PlaybackGen(7));
    assert_eq!(snap.media_id.as_deref(), Some("movie-30"));
    assert_eq!(snap.position_sec, 30);
}

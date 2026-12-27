//! Acceptance tests for KA-2 `kernel::effect_executor` (`EffectExecutor`).
//!
//! Offline only: pure constructor-injected fake ports, deterministic
//! channel/atomic synchronization (zero sleeps, zero wall-clock assertions),
//! zero concrete OS crate imports, zero skip markers.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};

use contracts::common::{DeviceId, PlaybackGen};
use contracts::data::DataError;
use contracts::kernel::{ClientCommand, CoreEvent, PlaybackPhase, ToastKind};
use contracts::provider::{DrmScheme, EpgEntry, ProviderError, ProviderId, ResolvedStream};
use kernel::effect_executor::{map_media_event, EffectExecutor, StreamResolver};
use kernel_catalog::{CatalogBackend, CatalogSection, CatalogService, SearchResult};
use kernel_device::{
    AudioRouteInfo, AudioRouteKind, DeviceError, DevicePorts, DeviceService, NetworkSnapshot,
};
use kernel_eventbus::EventBus;
use kernel_playback::{PlaybackEffect, PlaybackService};
use kernel_ports::fake::FakeClock;
use kernel_ports::{MediaEvent, OsCommandPort, PlaySpec, PortError};
use kernel_router::{KernelRouter, RouterCommand};

// --- Fake OsCommandPort recording every fenced playback command ---

#[derive(Debug, Clone, PartialEq, Eq)]
enum OsCall {
    Play(PlaySpec),
    Stop(u64),
    Pause(u64),
    Resume(u64),
    Seek { expected_gen: u64, position_sec: u64 },
}

#[derive(Default)]
struct FakeOsCommandPort {
    calls: Mutex<Vec<OsCall>>,
}

impl FakeOsCommandPort {
    fn calls(&self) -> Vec<OsCall> {
        self.calls.lock().unwrap().clone()
    }

    fn played(&self) -> Vec<PlaySpec> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter_map(|call| match call {
                OsCall::Play(spec) => Some(spec.clone()),
                _ => None,
            })
            .collect()
    }
}

impl OsCommandPort for FakeOsCommandPort {
    fn play(&self, spec: PlaySpec) -> Result<(), PortError> {
        self.calls.lock().unwrap().push(OsCall::Play(spec));
        Ok(())
    }

    fn stop(&self, expected_gen: u64) -> Result<(), PortError> {
        self.calls.lock().unwrap().push(OsCall::Stop(expected_gen));
        Ok(())
    }

    fn pause(&self, expected_gen: u64) -> Result<(), PortError> {
        self.calls.lock().unwrap().push(OsCall::Pause(expected_gen));
        Ok(())
    }

    fn resume(&self, expected_gen: u64) -> Result<(), PortError> {
        self.calls.lock().unwrap().push(OsCall::Resume(expected_gen));
        Ok(())
    }

    fn seek(&self, expected_gen: u64, position_sec: u64) -> Result<(), PortError> {
        self.calls.lock().unwrap().push(OsCall::Seek {
            expected_gen,
            position_sec,
        });
        Ok(())
    }
}

// --- Deterministic fake StreamResolver with optional barrier/channel gating ---

struct GatedStep {
    entered_tx: Sender<()>,
    release_rx: Mutex<Receiver<()>>,
    observed_cancel: Arc<AtomicBool>,
    result: Result<ResolvedStream, ProviderError>,
}

struct FakeStreamResolver {
    immediate: Mutex<HashMap<String, Result<ResolvedStream, ProviderError>>>,
    gated: Mutex<HashMap<String, Arc<GatedStep>>>,
}

impl FakeStreamResolver {
    fn new() -> Self {
        Self {
            immediate: Mutex::new(HashMap::new()),
            gated: Mutex::new(HashMap::new()),
        }
    }

    fn set_immediate(&self, media_id: &str, result: Result<ResolvedStream, ProviderError>) {
        self.immediate
            .lock()
            .unwrap()
            .insert(media_id.to_owned(), result);
    }

    fn set_gated(
        &self,
        media_id: &str,
        result: Result<ResolvedStream, ProviderError>,
    ) -> (Receiver<()>, Sender<()>, Arc<AtomicBool>) {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let observed_cancel = Arc::new(AtomicBool::new(false));
        let step = Arc::new(GatedStep {
            entered_tx,
            release_rx: Mutex::new(release_rx),
            observed_cancel: Arc::clone(&observed_cancel),
            result,
        });
        self.gated.lock().unwrap().insert(media_id.to_owned(), step);
        (entered_rx, release_tx, observed_cancel)
    }
}

impl StreamResolver for FakeStreamResolver {
    fn resolve(&self, media_id: &str, cancel: &AtomicBool) -> Result<ResolvedStream, ProviderError> {
        let gated_step = self.gated.lock().unwrap().get(media_id).cloned();
        if let Some(step) = gated_step {
            let _ = step.entered_tx.send(());
            let _ = step.release_rx.lock().unwrap().recv();
            step.observed_cancel
                .store(cancel.load(Ordering::Acquire), Ordering::Release);
            return step.result.clone();
        }
        self.immediate
            .lock()
            .unwrap()
            .get(media_id)
            .cloned()
            .unwrap_or_else(|| {
                Err(ProviderError::NotFound {
                    resource: media_id.to_owned(),
                })
            })
    }
}

// --- Minimal fake KernelRouter dependencies ---

#[derive(Default)]
struct StubDevicePorts;

impl DevicePorts for StubDevicePorts {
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
            label: device_id.to_owned(),
        })
    }

    fn network_status(&self) -> Result<NetworkSnapshot, DeviceError> {
        Ok(NetworkSnapshot {
            connected: true,
            interface: None,
            ssid: None,
            signal_dbm: None,
        })
    }
}

#[derive(Default)]
struct StubCatalogBackend;

impl CatalogBackend for StubCatalogBackend {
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

fn build_router() -> (
    KernelRouter<StubDevicePorts, StubCatalogBackend, FakeClock>,
    EventBus,
) {
    let eventbus = EventBus::new();
    let playback = PlaybackService::new(eventbus.clone());
    let device = DeviceService::new(
        StubDevicePorts,
        AudioRouteInfo {
            kind: AudioRouteKind::Hdmi,
            device_id: DeviceId("hdmi-0".to_owned()).0,
            label: "HDMI".to_owned(),
        },
    );
    let catalog = CatalogService::new(StubCatalogBackend, FakeClock::new(1_000, 1_000));
    let router = KernelRouter::new(playback, device, catalog, eventbus.clone());
    (router, eventbus)
}

fn resolved_stream(media_id: &str, uri: &str) -> ResolvedStream {
    ResolvedStream {
        media_id: media_id.to_owned(),
        uri: uri.to_owned(),
        drm_scheme: DrmScheme::None,
        expires_at_epoch_sec: None,
        is_live: true,
    }
}

#[test]
fn effect_executor_is_generic_over_os_command_port_and_dispatches_resolved_play_spec() {
    let os = Arc::new(FakeOsCommandPort::default());
    let resolver = Arc::new(FakeStreamResolver::new());
    resolver.set_immediate(
        "channel-1",
        Ok(resolved_stream("channel-1", "https://cdn.example/live/1.m3u8")),
    );

    let (router_tx, router_rx) = mpsc::channel();
    let mut executor: EffectExecutor<FakeOsCommandPort, FakeStreamResolver> =
        EffectExecutor::new(Arc::clone(&os), Arc::clone(&resolver), router_tx);

    executor.execute(PlaybackEffect::ResolveAndPlay {
        media_id: "channel-1".to_owned(),
        gen: PlaybackGen(1),
    });
    executor.join_all();

    assert_eq!(
        os.played(),
        vec![PlaySpec {
            gen: 1,
            url: "https://cdn.example/live/1.m3u8".to_owned(),
            start_position_sec: None,
            headers: Vec::new(),
        }]
    );
    assert_eq!(router_rx.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn effect_executor_forwards_control_effects_to_os_command_port() {
    let os = Arc::new(FakeOsCommandPort::default());
    let resolver = Arc::new(FakeStreamResolver::new());
    let (router_tx, _router_rx) = mpsc::channel();
    let mut executor = EffectExecutor::new(Arc::clone(&os), Arc::clone(&resolver), router_tx);

    executor.execute_all([
        PlaybackEffect::PausePlayback {
            gen: PlaybackGen(7),
        },
        PlaybackEffect::ResumePlayback {
            gen: PlaybackGen(7),
        },
        PlaybackEffect::SeekPlayback {
            gen: PlaybackGen(7),
            position_sec: 42,
        },
        PlaybackEffect::StopPlayback {
            gen: PlaybackGen(7),
            immediate_ui_only: true,
        },
        PlaybackEffect::StopPlayback {
            gen: PlaybackGen(7),
            immediate_ui_only: false,
        },
    ]);

    assert_eq!(
        os.calls(),
        vec![
            OsCall::Pause(7),
            OsCall::Resume(7),
            OsCall::Seek {
                expected_gen: 7,
                position_sec: 42,
            },
            OsCall::Stop(7),
        ]
    );
}

#[test]
fn cancel_resolve_sets_atomic_flag_and_suppresses_stale_play_spec() {
    let os = Arc::new(FakeOsCommandPort::default());
    let resolver = Arc::new(FakeStreamResolver::new());
    let (entered_rx, release_tx, observed_cancel) = resolver.set_gated(
        "stale-movie",
        Ok(resolved_stream("stale-movie", "https://cdn.example/stale.m3u8")),
    );

    let (router_tx, router_rx) = mpsc::channel();
    let mut executor = EffectExecutor::new(Arc::clone(&os), Arc::clone(&resolver), router_tx);

    executor.execute(PlaybackEffect::ResolveAndPlay {
        media_id: "stale-movie".to_owned(),
        gen: PlaybackGen(1),
    });

    // Wait deterministically until worker is blocked inside StreamResolver::resolve.
    entered_rx.recv().expect("resolver worker should enter resolve");

    executor.execute(PlaybackEffect::CancelResolve {
        gen: PlaybackGen(1),
    });
    release_tx.send(()).expect("release worker");
    executor.join_all();

    assert!(
        observed_cancel.load(Ordering::Acquire),
        "per-PlaybackGen AtomicBool must be set when CancelResolve is executed"
    );
    assert!(
        os.played().is_empty(),
        "Os::play must never be called for a cancelled PlaybackGen"
    );
    assert_eq!(router_rx.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn superseding_generation_cancels_prior_resolve_and_plays_only_latest() {
    let os = Arc::new(FakeOsCommandPort::default());
    let resolver = Arc::new(FakeStreamResolver::new());
    let (entered_rx, release_tx, gen1_cancelled) = resolver.set_gated(
        "movie-1",
        Ok(resolved_stream("movie-1", "https://cdn.example/1.m3u8")),
    );
    resolver.set_immediate(
        "movie-2",
        Ok(resolved_stream("movie-2", "https://cdn.example/2.m3u8")),
    );

    let (router_tx, router_rx) = mpsc::channel();
    let mut executor = EffectExecutor::new(Arc::clone(&os), Arc::clone(&resolver), router_tx);

    executor.execute(PlaybackEffect::ResolveAndPlay {
        media_id: "movie-1".to_owned(),
        gen: PlaybackGen(1),
    });
    entered_rx.recv().expect("gen 1 worker should enter resolve");

    // Superseding with gen 2 must flip gen 1's cancellation flag.
    executor.execute(PlaybackEffect::ResolveAndPlay {
        media_id: "movie-2".to_owned(),
        gen: PlaybackGen(2),
    });
    release_tx.send(()).expect("release gen 1 worker");
    executor.join_all();

    assert!(
        gen1_cancelled.load(Ordering::Acquire),
        "superseded gen 1 AtomicBool must be set"
    );
    assert_eq!(
        os.played(),
        vec![PlaySpec {
            gen: 2,
            url: "https://cdn.example/2.m3u8".to_owned(),
            start_position_sec: None,
            headers: Vec::new(),
        }],
        "only the latest active generation may call Os::play"
    );
    assert_eq!(router_rx.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn drm_unsupported_emits_stream_failed_and_routes_to_kernel_router() {
    let os = Arc::new(FakeOsCommandPort::default());
    let resolver = Arc::new(FakeStreamResolver::new());
    resolver.set_immediate(
        "drm-movie",
        Err(ProviderError::DrmUnsupported {
            scheme: DrmScheme::Widevine,
        }),
    );

    let (mut router, eventbus) = build_router();
    let sub = eventbus.subscribe();
    let (router_tx, router_rx) = mpsc::channel();
    let mut executor = EffectExecutor::new(Arc::clone(&os), Arc::clone(&resolver), router_tx);

    router
        .submit(RouterCommand::Client(ClientCommand::Play {
            media_id: "drm-movie".to_owned(),
            gen: PlaybackGen(3),
        }))
        .expect("submit Play");
    router.drain_all().expect("drain Play");
    let effects = router.drain_effects();
    executor.execute_all(effects);
    executor.join_all();

    assert!(
        os.played().is_empty(),
        "DrmUnsupported must fail fast without calling Os::play"
    );

    let cmd = router_rx
        .try_recv()
        .expect("DrmUnsupported must emit RouterCommand::StreamFailed");
    match &cmd {
        RouterCommand::StreamFailed { gen, error } => {
            assert_eq!(*gen, PlaybackGen(3));
            let lower = error.to_ascii_lowercase();
            assert!(
                lower.contains("drm") && lower.contains("widevine"),
                "error message must describe unsupported DRM scheme, got: {error}"
            );
        }
        other => panic!("expected RouterCommand::StreamFailed, got {other:?}"),
    }

    // Drain prior PlaybackState event from Play, then feed StreamFailed back into KernelRouter.
    while sub.try_recv().is_some() {}
    router.submit(cmd).expect("submit StreamFailed");
    router.drain_all().expect("drain StreamFailed");

    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Idle);
    let mut saw_error_toast = false;
    while let Some(ev) = sub.try_recv() {
        if matches!(
            ev,
            CoreEvent::Toast {
                kind: ToastKind::Error,
                ..
            }
        ) {
            saw_error_toast = true;
        }
    }
    assert!(
        saw_error_toast,
        "KernelRouter must publish an Error toast on StreamFailed"
    );
}

#[test]
fn cancelled_resolve_error_is_suppressed_and_does_not_emit_stream_failed() {
    let os = Arc::new(FakeOsCommandPort::default());
    let resolver = Arc::new(FakeStreamResolver::new());
    let (entered_rx, release_tx, observed_cancel) = resolver.set_gated(
        "cancelled-drm",
        Err(ProviderError::DrmUnsupported {
            scheme: DrmScheme::PlayReady,
        }),
    );

    let (router_tx, router_rx) = mpsc::channel();
    let mut executor = EffectExecutor::new(Arc::clone(&os), Arc::clone(&resolver), router_tx);

    executor.execute(PlaybackEffect::ResolveAndPlay {
        media_id: "cancelled-drm".to_owned(),
        gen: PlaybackGen(4),
    });
    entered_rx.recv().expect("resolver worker entered");
    executor.execute(PlaybackEffect::CancelResolve {
        gen: PlaybackGen(4),
    });
    release_tx.send(()).expect("release worker");
    executor.join_all();

    assert!(observed_cancel.load(Ordering::Acquire));
    assert!(os.played().is_empty());
    assert_eq!(
        router_rx.try_recv(),
        Err(TryRecvError::Empty),
        "stale resolve errors must be suppressed after cancellation"
    );
}

#[test]
fn media_event_pump_maps_and_forwards_events_into_kernel_router() {
    assert_eq!(
        map_media_event(MediaEvent::Started { gen: 1 }),
        Some(RouterCommand::StreamReady {
            gen: PlaybackGen(1),
        })
    );
    assert_eq!(
        map_media_event(MediaEvent::Buffering { gen: 1 }),
        Some(RouterCommand::Buffering {
            gen: PlaybackGen(1),
        })
    );
    assert_eq!(
        map_media_event(MediaEvent::Position {
            gen: 1,
            position_sec: 12,
        }),
        None
    );
    assert_eq!(
        map_media_event(MediaEvent::Paused { gen: 1 }),
        Some(RouterCommand::Client(ClientCommand::Pause {
            expected_gen: PlaybackGen(1),
        }))
    );
    assert_eq!(
        map_media_event(MediaEvent::Eof { gen: 1 }),
        Some(RouterCommand::Client(ClientCommand::Stop {
            expected_gen: PlaybackGen(1),
        }))
    );
    assert_eq!(
        map_media_event(MediaEvent::Error {
            gen: 2,
            message: "decoder fault".to_owned(),
        }),
        Some(RouterCommand::StreamFailed {
            gen: PlaybackGen(2),
            error: "decoder fault".to_owned(),
        })
    );

    let os = Arc::new(FakeOsCommandPort::default());
    let resolver = Arc::new(FakeStreamResolver::new());
    let (router_tx, router_rx) = mpsc::channel();
    let executor = EffectExecutor::new(os, resolver, router_tx);
    let (mut router, eventbus) = build_router();
    let sub = eventbus.subscribe();

    router
        .submit(RouterCommand::Client(ClientCommand::Play {
            media_id: "live-1".to_owned(),
            gen: PlaybackGen(1),
        }))
        .unwrap();
    router.drain_all().unwrap();
    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Resolving);

    // Pump Started -> Buffering -> Position (ignored) -> Started -> Paused -> Eof
    for ev in [
        MediaEvent::Started { gen: 1 },
        MediaEvent::Buffering { gen: 1 },
        MediaEvent::Position {
            gen: 1,
            position_sec: 12,
        },
        MediaEvent::Started { gen: 1 },
        MediaEvent::Paused { gen: 1 },
        MediaEvent::Eof { gen: 1 },
    ] {
        executor.pump_media_event(ev);
    }

    let expected_phases = [
        PlaybackPhase::Playing,
        PlaybackPhase::Buffering,
        PlaybackPhase::Playing,
        PlaybackPhase::Paused,
        PlaybackPhase::Idle,
    ];
    for expected in expected_phases {
        let cmd = router_rx
            .try_recv()
            .expect("pumped MediaEvent should enqueue RouterCommand");
        router.submit(cmd).unwrap();
        router.drain_all().unwrap();
        assert_eq!(router.playback().snapshot().phase, expected);
    }
    assert_eq!(router_rx.try_recv(), Err(TryRecvError::Empty));

    // Error event routes StreamFailed back into KernelRouter and emits Error toast.
    router
        .submit(RouterCommand::Client(ClientCommand::Play {
            media_id: "live-2".to_owned(),
            gen: PlaybackGen(2),
        }))
        .unwrap();
    router.drain_all().unwrap();
    while sub.try_recv().is_some() {}

    executor.pump_media_event(MediaEvent::Error {
        gen: 2,
        message: "decoder fault".to_owned(),
    });
    let err_cmd = router_rx.try_recv().expect("Error must forward StreamFailed");
    router.submit(err_cmd).unwrap();
    router.drain_all().unwrap();

    assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Idle);
    let mut saw_decoder_toast = false;
    while let Some(ev) = sub.try_recv() {
        if matches!(
            ev,
            CoreEvent::Toast {
                kind: ToastKind::Error,
                ref message,
            } if message == "decoder fault"
        ) {
            saw_decoder_toast = true;
        }
    }
    assert!(saw_decoder_toast);
}

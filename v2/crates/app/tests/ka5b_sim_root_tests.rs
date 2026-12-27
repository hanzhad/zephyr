//! Acceptance tests for KA-5b: `SimApp` composition root wiring.
//!
//! Grounded in KA-5b Acceptance Criteria:
//! - `build_sim_app()` registers both `SweetTvProvider` and `YouTubeProvider`
//!   alongside `MockProvider`.
//! - Sending a play effect through `effects()` and calling
//!   `drain_effect_commands()` records the OS command in
//!   `recorded_os_commands()` AND feeds `StreamReady` / `StreamFailed` into
//!   `KernelRouter` without dropping `router_rx`.
//!
//! Zero `#[ignore]`, zero `.skip(`, zero `Instant`/`elapsed()`.

use app::{build_sim_app, RecordedOsCommand};
use contracts::common::PlaybackGen;
use contracts::kernel::{ClientCommand, CoreEvent, PlaybackPhase, ToastKind};
use contracts::provider::ProviderId;
use kernel::KernelIngressPort;
use kernel_playback::PlaybackEffect;
use kernel_ports::MediaEvent;

#[test]
fn sim_app_registers_sweettv_and_youtube_providers() {
    let app = build_sim_app();
    let registry = app.kernel().providers();
    let ids: Vec<String> = registry.list_ids().into_iter().map(|id| id.0).collect();

    assert!(
        registry.get(&ProviderId("mock".to_owned())).is_ok(),
        "expected mock provider to remain registered, got: {ids:?}"
    );
    assert!(
        registry.get(&ProviderId("sweettv".to_owned())).is_ok(),
        "expected SweetTvProvider (\"sweettv\") to be registered, got: {ids:?}"
    );
    assert!(
        registry.get(&ProviderId("youtube".to_owned())).is_ok(),
        "expected YouTubeProvider (\"youtube\") to be registered, got: {ids:?}"
    );
}

#[test]
fn sim_app_records_play_os_command_and_feeds_stream_ready_to_router() {
    let mut app = build_sim_app();
    let sub = app.kernel().subscribe();

    // Seed playback state for gen 1 so StreamReady transitions cleanly to Playing.
    app.kernel_mut()
        .submit_command(ClientCommand::Play {
            media_id: "mock-live-1".to_owned(),
            gen: PlaybackGen(1),
        })
        .expect("Play command should enqueue");
    app.kernel_mut()
        .drain_all()
        .expect("draining Play command should succeed");

    // 1. Known catalog item resolves and records an OS Play command.
    app.effects_mut().execute(PlaybackEffect::ResolveAndPlay {
        media_id: "mock-live-1".to_owned(),
        gen: PlaybackGen(1),
    });
    app.effects_mut().join_all();

    let recorded = app.recorded_os_commands();
    assert!(
        recorded.iter().any(|cmd| matches!(
            cmd,
            RecordedOsCommand::Play(spec) if spec.gen == 1 && spec.url.contains("mock-live-1")
        )),
        "expected SimOsCommandPort to record Play for mock-live-1, got: {recorded:?}"
    );

    // 2. MediaEvent::Started flows through live router_rx -> drain_effect_commands() -> KernelRouter.
    app.effects().pump_media_event(MediaEvent::Started { gen: 1 });
    let drained = app.drain_effect_commands();
    assert_eq!(drained, 1, "expected StreamReady command to be drained");

    let mut saw_playing = false;
    while let Some(ev) = sub.try_recv() {
        if let CoreEvent::PlaybackState { snapshot, .. } = ev {
            if snapshot.gen == PlaybackGen(1) && snapshot.phase == PlaybackPhase::Playing {
                saw_playing = true;
            }
        }
    }
    assert!(
        saw_playing,
        "expected Playing PlaybackState event after draining StreamReady"
    );
}

#[test]
fn sim_app_feeds_stream_failed_to_router_for_unknown_media() {
    let mut app = build_sim_app();
    let sub = app.kernel().subscribe();

    // Seed playback state for gen 2 so StreamFailed is applied to the active gen.
    app.kernel_mut()
        .submit_command(ClientCommand::Play {
            media_id: "does-not-exist".to_owned(),
            gen: PlaybackGen(2),
        })
        .expect("Play command should enqueue");
    app.kernel_mut()
        .drain_all()
        .expect("draining Play command should succeed");

    // Clear prior events before triggering the effect.
    while sub.try_recv().is_some() {}

    app.effects_mut().execute(PlaybackEffect::ResolveAndPlay {
        media_id: "does-not-exist".to_owned(),
        gen: PlaybackGen(2),
    });
    app.effects_mut().join_all();

    let recorded = app.recorded_os_commands();
    assert!(
        !recorded.iter().any(|cmd| matches!(
            cmd,
            RecordedOsCommand::Play(spec) if spec.gen == 2
        )),
        "did not expect OS Play command for unknown media ID, got: {recorded:?}"
    );

    let drained = app.drain_effect_commands();
    assert_eq!(
        drained, 1,
        "expected StreamFailed command for unknown media ID to be drained"
    );

    let mut saw_error_toast = false;
    let mut saw_idle = false;
    while let Some(ev) = sub.try_recv() {
        match ev {
            CoreEvent::Toast {
                kind: ToastKind::Error,
                ..
            } => {
                saw_error_toast = true;
            }
            CoreEvent::PlaybackState { snapshot, .. }
                if snapshot.phase == PlaybackPhase::Idle =>
            {
                saw_idle = true;
            }
            _ => {}
        }
    }
    assert!(
        saw_idle,
        "expected PlaybackPhase::Idle after draining StreamFailed"
    );
    assert!(
        saw_error_toast,
        "expected ToastKind::Error event after draining StreamFailed"
    );
}

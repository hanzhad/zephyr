//! KA-1 test-writer acceptance tests for `kernel-playback`.
//!
//! Covers:
//! - `PlaybackEffect` emission for `ResolveAndPlay`, `CancelResolve`,
//!   `StopPlayback { gen, immediate_ui_only }`, `PausePlayback`, `ResumePlayback`,
//!   and `SeekPlayback`.
//! - `PlaybackPhase::Buffering` transitions (`Resolving` -> `Buffering` -> `Playing`,
//!   `Playing` -> `Buffering` -> `Playing`, stale-gen rejection, `Stop`/`Back` from `Buffering`).
//! - `on_stream_failed(gen, error)` generation fencing and error toast emission.
//! - `ClientCommand::Resync { since_rev }` replaying current `PlaybackState` and `AudioState`.

use contracts::common::{KeyCode, PlaybackGen};
use contracts::kernel::{
    AudioControlCmd, ClientCommand, CoreEvent, PlaybackPhase, ToastKind,
};
use kernel_playback::{PlaybackEffect, PlaybackService};
use kernel_ports::fake::RecordingEventPublisher;

#[test]
fn playback_effects_cover_resolve_pause_resume_seek_stop_and_cancel() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    // Play emits ResolveAndPlay.
    svc.handle_command(ClientCommand::Play {
        media_id: "movie-1".to_string(),
        gen: PlaybackGen(1),
    })
    .unwrap();
    assert_eq!(
        svc.drain_effects(),
        vec![PlaybackEffect::ResolveAndPlay {
            media_id: "movie-1".to_string(),
            gen: PlaybackGen(1),
        }]
    );

    // Switching while Resolving emits CancelResolve for old gen + ResolveAndPlay for new gen.
    svc.handle_command(ClientCommand::Play {
        media_id: "movie-2".to_string(),
        gen: PlaybackGen(2),
    })
    .unwrap();
    assert_eq!(
        svc.drain_effects(),
        vec![
            PlaybackEffect::CancelResolve {
                gen: PlaybackGen(1),
            },
            PlaybackEffect::ResolveAndPlay {
                media_id: "movie-2".to_string(),
                gen: PlaybackGen(2),
            },
        ]
    );

    // Ready -> Playing -> Pause -> Resume -> Seek -> Stop.
    svc.on_stream_ready(PlaybackGen(2)).unwrap();
    assert!(svc.drain_effects().is_empty());

    svc.handle_command(ClientCommand::Pause {
        expected_gen: PlaybackGen(2),
    })
    .unwrap();
    assert_eq!(
        svc.drain_effects(),
        vec![PlaybackEffect::PausePlayback {
            gen: PlaybackGen(2),
        }]
    );

    svc.handle_command(ClientCommand::Resume {
        expected_gen: PlaybackGen(2),
    })
    .unwrap();
    assert_eq!(
        svc.drain_effects(),
        vec![PlaybackEffect::ResumePlayback {
            gen: PlaybackGen(2),
        }]
    );

    svc.handle_command(ClientCommand::Seek {
        expected_gen: PlaybackGen(2),
        position_sec: 42,
    })
    .unwrap();
    assert_eq!(
        svc.drain_effects(),
        vec![PlaybackEffect::SeekPlayback {
            gen: PlaybackGen(2),
            position_sec: 42,
        }]
    );

    svc.handle_command(ClientCommand::Stop {
        expected_gen: PlaybackGen(2),
    })
    .unwrap();
    assert_eq!(
        svc.drain_effects(),
        vec![PlaybackEffect::StopPlayback {
            gen: PlaybackGen(2),
            immediate_ui_only: false,
        }]
    );
}

#[test]
fn back_emits_immediate_ui_only_stop_and_cancels_when_resolving() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    // BACK while Resolving emits CancelResolve + StopPlayback { immediate_ui_only: true }.
    svc.handle_command(ClientCommand::Play {
        media_id: "live-1".to_string(),
        gen: PlaybackGen(5),
    })
    .unwrap();
    let _ = svc.drain_effects();

    svc.handle_command(ClientCommand::HardwareKey(KeyCode::Back))
        .unwrap();
    assert_eq!(
        svc.drain_effects(),
        vec![
            PlaybackEffect::CancelResolve {
                gen: PlaybackGen(5),
            },
            PlaybackEffect::StopPlayback {
                gen: PlaybackGen(5),
                immediate_ui_only: true,
            },
        ]
    );

    // BACK while Playing emits StopPlayback { immediate_ui_only: true }.
    svc.handle_command(ClientCommand::Play {
        media_id: "movie-5".to_string(),
        gen: PlaybackGen(6),
    })
    .unwrap();
    svc.on_stream_ready(PlaybackGen(6)).unwrap();
    let _ = svc.drain_effects();

    svc.handle_command(ClientCommand::HardwareKey(KeyCode::Back))
        .unwrap();
    assert_eq!(
        svc.drain_effects(),
        vec![PlaybackEffect::StopPlayback {
            gen: PlaybackGen(6),
            immediate_ui_only: true,
        }]
    );
}

#[test]
fn buffering_transitions_and_generation_fencing() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    // Buffering in Idle is ignored.
    svc.on_buffering(PlaybackGen(0)).unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);

    // Resolving -> Buffering -> Playing.
    svc.handle_command(ClientCommand::Play {
        media_id: "stream-1".to_string(),
        gen: PlaybackGen(1),
    })
    .unwrap();
    svc.on_buffering(PlaybackGen(1)).unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Buffering);

    // Stale gen buffering is ignored.
    svc.on_buffering(PlaybackGen(99)).unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Buffering);

    // Stream ready from Buffering transitions to Playing.
    svc.on_stream_ready(PlaybackGen(1)).unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);

    // Playing -> Buffering -> Back -> Idle.
    svc.on_buffering(PlaybackGen(1)).unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Buffering);

    svc.handle_command(ClientCommand::HardwareKey(KeyCode::Back))
        .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
}

#[test]
fn stream_failed_fences_stale_gen_and_transitions_current_gen_to_idle_with_toast() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "movie-err".to_string(),
        gen: PlaybackGen(3),
    })
    .unwrap();
    let events_before = publisher.events().len();

    // Stale gen dropped silently.
    svc.on_stream_failed(PlaybackGen(2), "old failure".to_string())
        .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Resolving);
    assert_eq!(svc.snapshot().gen, PlaybackGen(3));
    assert_eq!(publisher.events().len(), events_before);

    // Current gen transitions to Idle and emits error Toast.
    svc.on_stream_failed(PlaybackGen(3), "network timeout".to_string())
        .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(svc.snapshot().position_sec, 0);

    let new_events = &publisher.events()[events_before..];
    assert!(new_events.iter().any(|ev| matches!(
        ev,
        CoreEvent::PlaybackState { snapshot, .. }
            if snapshot.phase == PlaybackPhase::Idle && snapshot.gen == PlaybackGen(3)
    )));
    assert!(new_events.iter().any(|ev| matches!(
        ev,
        CoreEvent::Toast { kind: ToastKind::Error, message }
            if message == "network timeout"
    )));
}

#[test]
fn resync_replays_current_playback_and_audio_state() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "doc-1".to_string(),
        gen: PlaybackGen(4),
    })
    .unwrap();
    svc.on_stream_ready(PlaybackGen(4)).unwrap();
    svc.handle_command(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
        level_pct: 65,
    }))
    .unwrap();
    publisher.clear();

    svc.handle_command(ClientCommand::Resync { since_rev: 0 })
        .unwrap();

    let events = publisher.events();
    assert_eq!(events.len(), 2);
    assert!(matches!(
        &events[0],
        CoreEvent::PlaybackState { snapshot, .. }
            if snapshot.phase == PlaybackPhase::Playing
                && snapshot.gen == PlaybackGen(4)
                && snapshot.media_id.as_deref() == Some("doc-1")
    ));
    assert!(matches!(
        &events[1],
        CoreEvent::AudioState { snapshot, .. } if snapshot.volume_pct == 65
    ));
}

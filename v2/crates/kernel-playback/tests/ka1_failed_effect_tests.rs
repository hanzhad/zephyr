//! Regression tests for `on_stream_failed` effect emission in `kernel-playback`.

use contracts::common::PlaybackGen;
use contracts::kernel::{ClientCommand, CoreEvent, PlaybackPhase, ToastKind};
use kernel_playback::{MAX_PENDING_EFFECTS, PlaybackEffect, PlaybackService};
use kernel_ports::fake::RecordingEventPublisher;

#[test]
fn on_stream_failed_from_resolving_emits_cancel_resolve() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "movie-resolve-fail".to_string(),
        gen: PlaybackGen(10),
    })
    .unwrap();
    let _ = svc.drain_effects();
    publisher.clear();

    svc.on_stream_failed(PlaybackGen(10), "resolve error".to_string())
        .unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(svc.snapshot().position_sec, 0);
    assert_eq!(
        svc.drain_effects(),
        vec![PlaybackEffect::CancelResolve {
            gen: PlaybackGen(10),
        }]
    );
    assert!(publisher.events().iter().any(|ev| matches!(
        ev,
        CoreEvent::Toast {
            kind: ToastKind::Error,
            message
        } if message == "resolve error"
    )));
}

#[test]
fn on_stream_failed_from_playing_emits_immediate_stop_playback() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "movie-play-fail".to_string(),
        gen: PlaybackGen(11),
    })
    .unwrap();
    svc.on_stream_ready(PlaybackGen(11)).unwrap();
    let _ = svc.drain_effects();
    publisher.clear();

    svc.on_stream_failed(PlaybackGen(11), "decode error".to_string())
        .unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(svc.snapshot().position_sec, 0);
    assert_eq!(
        svc.drain_effects(),
        vec![PlaybackEffect::StopPlayback {
            gen: PlaybackGen(11),
            immediate_ui_only: true,
        }]
    );
    assert!(publisher.events().iter().any(|ev| matches!(
        ev,
        CoreEvent::Toast {
            kind: ToastKind::Error,
            message
        } if message == "decode error"
    )));
}

#[test]
fn on_stream_failed_from_buffering_and_paused_emits_immediate_stop_playback() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    // Buffering
    svc.handle_command(ClientCommand::Play {
        media_id: "movie-buf-fail".to_string(),
        gen: PlaybackGen(12),
    })
    .unwrap();
    svc.on_buffering(PlaybackGen(12)).unwrap();
    let _ = svc.drain_effects();

    svc.on_stream_failed(PlaybackGen(12), "buffer error".to_string())
        .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(
        svc.drain_effects(),
        vec![PlaybackEffect::StopPlayback {
            gen: PlaybackGen(12),
            immediate_ui_only: true,
        }]
    );

    // Paused
    svc.handle_command(ClientCommand::Play {
        media_id: "movie-pause-fail".to_string(),
        gen: PlaybackGen(13),
    })
    .unwrap();
    svc.on_stream_ready(PlaybackGen(13)).unwrap();
    svc.handle_command(ClientCommand::Pause {
        expected_gen: PlaybackGen(13),
    })
    .unwrap();
    let _ = svc.drain_effects();

    svc.on_stream_failed(PlaybackGen(13), "paused error".to_string())
        .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(
        svc.drain_effects(),
        vec![PlaybackEffect::StopPlayback {
            gen: PlaybackGen(13),
            immediate_ui_only: true,
        }]
    );
}

#[test]
fn undrained_effects_are_bounded_and_drop_oldest() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher);

    let total = MAX_PENDING_EFFECTS + 20;
    for i in 1..=total {
        svc.handle_command(ClientCommand::Play {
            media_id: format!("movie-{i}"),
            gen: PlaybackGen(i as u64),
        })
        .unwrap();
    }

    let drained = svc.drain_effects();
    assert!(drained.len() <= MAX_PENDING_EFFECTS);
    assert_eq!(drained.len(), MAX_PENDING_EFFECTS);
    assert_eq!(
        drained.last(),
        Some(&PlaybackEffect::ResolveAndPlay {
            media_id: format!("movie-{total}"),
            gen: PlaybackGen(total as u64),
        })
    );
    assert!(svc.drain_effects().is_empty());
}

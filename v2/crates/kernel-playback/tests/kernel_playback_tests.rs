//! Acceptance tests for `kernel-playback` pure orchestration state machine.
//!
//! Covers:
//! - Initial `Idle` state and `Play` -> `Resolving` -> `Playing` -> `Stop` -> `Idle` lifecycle.
//! - Stream switching with monotonic `PlaybackGen`.
//! - Generation fencing of stale `on_stream_ready` resolves and stale control commands.
//! - `Pause`, `Resume`, and `Seek` transitions and fencing.
//! - `AudioControl` (`SetVolume`, `SetMute`) operating in both `Idle` and `Playing` (gen-exempt).
//! - `BACK` (`KeyCode::Back`) cleanly resetting `Playing`, `Resolving`, and `Paused`
//!   to `Idle` with zero stale state (`HA-01`), and forwarding `BACK` when already `Idle`.
//! - Monotonic `state_rev` across published `CoreEvent` snapshots.

use contracts::common::{KeyCode, PlaybackGen};
use contracts::kernel::{
    AudioControlCmd, AudioSnapshot, ClientCommand, CoreEvent, PlaybackPhase, PlaybackSnapshot,
};
use kernel_playback::PlaybackService;
use kernel_ports::fake::RecordingEventPublisher;

fn playback_events(publisher: &RecordingEventPublisher) -> Vec<(u64, PlaybackSnapshot)> {
    publisher
        .events()
        .into_iter()
        .filter_map(|ev| match ev {
            CoreEvent::PlaybackState {
                state_rev,
                snapshot,
            } => Some((state_rev, snapshot)),
            _ => None,
        })
        .collect()
}

fn audio_events(publisher: &RecordingEventPublisher) -> Vec<(u64, AudioSnapshot)> {
    publisher
        .events()
        .into_iter()
        .filter_map(|ev| match ev {
            CoreEvent::AudioState {
                state_rev,
                snapshot,
            } => Some((state_rev, snapshot)),
            _ => None,
        })
        .collect()
}

fn all_state_revs(publisher: &RecordingEventPublisher) -> Vec<u64> {
    publisher
        .events()
        .into_iter()
        .filter_map(|ev| match ev {
            CoreEvent::PlaybackState { state_rev, .. }
            | CoreEvent::AudioState { state_rev, .. } => Some(state_rev),
            _ => None,
        })
        .collect()
}

#[test]
fn initial_state_is_idle_with_zero_gen_and_no_media() {
    let publisher = RecordingEventPublisher::new();
    let svc = PlaybackService::new(publisher.clone());

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().gen, PlaybackGen(0));
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(svc.snapshot().position_sec, 0);
    assert!(publisher.events().is_empty());
}

#[test]
fn play_resolve_ready_stop_lifecycle_publishes_monotonic_revs() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "movie-1".to_string(),
        gen: PlaybackGen(1),
    })
    .unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Resolving);
    assert_eq!(svc.snapshot().gen, PlaybackGen(1));
    assert_eq!(svc.snapshot().media_id.as_deref(), Some("movie-1"));
    assert_eq!(svc.snapshot().position_sec, 0);

    svc.on_stream_ready(PlaybackGen(1)).unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);
    assert_eq!(svc.snapshot().gen, PlaybackGen(1));
    assert_eq!(svc.snapshot().media_id.as_deref(), Some("movie-1"));

    svc.handle_command(ClientCommand::Stop {
        expected_gen: PlaybackGen(1),
    })
    .unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(svc.snapshot().position_sec, 0);

    let events = playback_events(&publisher);
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].1.phase, PlaybackPhase::Resolving);
    assert_eq!(events[1].1.phase, PlaybackPhase::Playing);
    assert_eq!(events[2].1.phase, PlaybackPhase::Idle);
    assert_eq!(events[2].1.media_id, None);

    let revs = all_state_revs(&publisher);
    assert!(revs[0] < revs[1] && revs[1] < revs[2]);
}

#[test]
fn switching_stream_replaces_media_resets_position_and_fences_stale_resolve() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "movie-a".to_string(),
        gen: PlaybackGen(1),
    })
    .unwrap();
    svc.on_stream_ready(PlaybackGen(1)).unwrap();
    svc.handle_command(ClientCommand::Seek {
        expected_gen: PlaybackGen(1),
        position_sec: 120,
    })
    .unwrap();
    assert_eq!(svc.snapshot().position_sec, 120);

    // Switch to a new stream with a higher generation.
    svc.handle_command(ClientCommand::Play {
        media_id: "movie-b".to_string(),
        gen: PlaybackGen(2),
    })
    .unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Resolving);
    assert_eq!(svc.snapshot().gen, PlaybackGen(2));
    assert_eq!(svc.snapshot().media_id.as_deref(), Some("movie-b"));
    assert_eq!(svc.snapshot().position_sec, 0);

    let count_before_stale = publisher.events().len();

    // Late ready for generation 1 must be fenced out.
    svc.on_stream_ready(PlaybackGen(1)).unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Resolving);
    assert_eq!(svc.snapshot().gen, PlaybackGen(2));
    assert_eq!(svc.snapshot().media_id.as_deref(), Some("movie-b"));
    assert_eq!(publisher.events().len(), count_before_stale);

    // Matching ready for generation 2 succeeds.
    svc.on_stream_ready(PlaybackGen(2)).unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);
    assert_eq!(svc.snapshot().gen, PlaybackGen(2));
    assert_eq!(svc.snapshot().media_id.as_deref(), Some("movie-b"));
}

#[test]
fn stale_play_pause_resume_seek_stop_commands_are_fenced() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "live-1".to_string(),
        gen: PlaybackGen(5),
    })
    .unwrap();
    svc.on_stream_ready(PlaybackGen(5)).unwrap();
    svc.handle_command(ClientCommand::Seek {
        expected_gen: PlaybackGen(5),
        position_sec: 42,
    })
    .unwrap();

    let count_before_stale = publisher.events().len();

    // Stale Play with lower or equal generation must be ignored.
    svc.handle_command(ClientCommand::Play {
        media_id: "stale-movie".to_string(),
        gen: PlaybackGen(4),
    })
    .unwrap();
    svc.handle_command(ClientCommand::Play {
        media_id: "dup-gen-movie".to_string(),
        gen: PlaybackGen(5),
    })
    .unwrap();

    // Stale Pause/Resume/Seek/Stop with mismatched generation must be ignored.
    svc.handle_command(ClientCommand::Pause {
        expected_gen: PlaybackGen(4),
    })
    .unwrap();
    svc.handle_command(ClientCommand::Resume {
        expected_gen: PlaybackGen(6),
    })
    .unwrap();
    svc.handle_command(ClientCommand::Seek {
        expected_gen: PlaybackGen(4),
        position_sec: 999,
    })
    .unwrap();
    svc.handle_command(ClientCommand::Stop {
        expected_gen: PlaybackGen(4),
    })
    .unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);
    assert_eq!(svc.snapshot().gen, PlaybackGen(5));
    assert_eq!(svc.snapshot().media_id.as_deref(), Some("live-1"));
    assert_eq!(svc.snapshot().position_sec, 42);
    assert_eq!(publisher.events().len(), count_before_stale);
}

#[test]
fn pause_resume_and_seek_transitions_work_with_matching_gen() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "ep-1".to_string(),
        gen: PlaybackGen(1),
    })
    .unwrap();
    svc.on_stream_ready(PlaybackGen(1)).unwrap();

    svc.handle_command(ClientCommand::Pause {
        expected_gen: PlaybackGen(1),
    })
    .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Paused);
    assert_eq!(svc.snapshot().gen, PlaybackGen(1));

    // Seeking while paused updates position without forcing Playing.
    svc.handle_command(ClientCommand::Seek {
        expected_gen: PlaybackGen(1),
        position_sec: 300,
    })
    .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Paused);
    assert_eq!(svc.snapshot().position_sec, 300);

    svc.handle_command(ClientCommand::Resume {
        expected_gen: PlaybackGen(1),
    })
    .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);
    assert_eq!(svc.snapshot().position_sec, 300);

    svc.handle_command(ClientCommand::Seek {
        expected_gen: PlaybackGen(1),
        position_sec: 450,
    })
    .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);
    assert_eq!(svc.snapshot().position_sec, 450);
}

#[test]
fn seek_while_idle_or_resolving_is_ignored() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Seek {
        expected_gen: PlaybackGen(0),
        position_sec: 10,
    })
    .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().position_sec, 0);
    assert!(publisher.events().is_empty());

    svc.handle_command(ClientCommand::Play {
        media_id: "clip".to_string(),
        gen: PlaybackGen(1),
    })
    .unwrap();
    let count_after_play = publisher.events().len();

    svc.handle_command(ClientCommand::Seek {
        expected_gen: PlaybackGen(1),
        position_sec: 55,
    })
    .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Resolving);
    assert_eq!(svc.snapshot().position_sec, 0);
    assert_eq!(publisher.events().len(), count_after_play);
}

#[test]
fn volume_and_mute_controls_apply_in_idle_and_playing_without_gen_fencing() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    // Volume and mute work while Idle.
    svc.handle_command(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
        level_pct: 65,
    }))
    .unwrap();
    assert_eq!(svc.audio_snapshot().volume_pct, 65);
    assert!(!svc.audio_snapshot().muted);

    // Volume above 100 is clamped to 100.
    svc.handle_command(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
        level_pct: 150,
    }))
    .unwrap();
    assert_eq!(svc.audio_snapshot().volume_pct, 100);

    svc.handle_command(ClientCommand::AudioControl(AudioControlCmd::SetMute {
        muted: true,
    }))
    .unwrap();
    assert!(svc.audio_snapshot().muted);

    // Start playback and verify AudioControl remains active and leaves playback untouched.
    svc.handle_command(ClientCommand::Play {
        media_id: "concert".to_string(),
        gen: PlaybackGen(3),
    })
    .unwrap();
    svc.on_stream_ready(PlaybackGen(3)).unwrap();

    svc.handle_command(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
        level_pct: 30,
    }))
    .unwrap();
    svc.handle_command(ClientCommand::AudioControl(AudioControlCmd::SetMute {
        muted: false,
    }))
    .unwrap();

    assert_eq!(svc.audio_snapshot().volume_pct, 30);
    assert!(!svc.audio_snapshot().muted);
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);
    assert_eq!(svc.snapshot().gen, PlaybackGen(3));

    let a_events = audio_events(&publisher);
    assert_eq!(a_events.len(), 5);
    let revs = all_state_revs(&publisher);
    for pair in revs.windows(2) {
        assert!(pair[0] < pair[1], "state_rev must strictly increase: {revs:?}");
    }
}

#[test]
fn back_during_playing_resets_to_idle_with_zero_stale_state() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "movie-playing".to_string(),
        gen: PlaybackGen(10),
    })
    .unwrap();
    svc.on_stream_ready(PlaybackGen(10)).unwrap();
    svc.handle_command(ClientCommand::Seek {
        expected_gen: PlaybackGen(10),
        position_sec: 777,
    })
    .unwrap();

    svc.handle_command(ClientCommand::HardwareKey(KeyCode::Back))
        .unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(svc.snapshot().position_sec, 0);

    // Late ready for the stopped generation must stay Idle.
    let count_after_back = publisher.events().len();
    svc.on_stream_ready(PlaybackGen(10)).unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(svc.snapshot().position_sec, 0);
    assert_eq!(publisher.events().len(), count_after_back);

    // BACK while active must NOT be forwarded as a navigation key event.
    assert!(
        !publisher
            .events()
            .iter()
            .any(|ev| matches!(ev, CoreEvent::HardwareKey(KeyCode::Back))),
        "BACK while Playing should stop playback instead of forwarding to BackStack"
    );
}

#[test]
fn back_during_resolving_resets_to_idle_and_fences_late_ready() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "slow-stream".to_string(),
        gen: PlaybackGen(7),
    })
    .unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Resolving);

    svc.handle_command(ClientCommand::HardwareKey(KeyCode::Back))
        .unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(svc.snapshot().position_sec, 0);

    // Late resolve for cancelled generation 7 must never resurrect playback.
    let count_after_back = publisher.events().len();
    svc.on_stream_ready(PlaybackGen(7)).unwrap();
    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(publisher.events().len(), count_after_back);
}

#[test]
fn back_during_paused_resets_to_idle_and_clears_position() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::Play {
        media_id: "paused-movie".to_string(),
        gen: PlaybackGen(2),
    })
    .unwrap();
    svc.on_stream_ready(PlaybackGen(2)).unwrap();
    svc.handle_command(ClientCommand::Seek {
        expected_gen: PlaybackGen(2),
        position_sec: 180,
    })
    .unwrap();
    svc.handle_command(ClientCommand::Pause {
        expected_gen: PlaybackGen(2),
    })
    .unwrap();

    svc.handle_command(ClientCommand::HardwareKey(KeyCode::Back))
        .unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(svc.snapshot().position_sec, 0);
}

#[test]
fn back_while_idle_forwards_hardware_key_unchanged() {
    let publisher = RecordingEventPublisher::new();
    let mut svc = PlaybackService::new(publisher.clone());

    svc.handle_command(ClientCommand::HardwareKey(KeyCode::Back))
        .unwrap();

    assert_eq!(svc.snapshot().phase, PlaybackPhase::Idle);
    assert_eq!(svc.snapshot().media_id, None);
    assert_eq!(
        publisher.events(),
        vec![CoreEvent::HardwareKey(KeyCode::Back)]
    );
}

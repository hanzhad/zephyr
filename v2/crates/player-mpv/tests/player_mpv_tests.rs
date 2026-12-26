use player_mpv::{DriverCommand, FakeMpvDriver, MpvError, MpvPlayer, PlaybackState};

#[test]
fn new_player_starts_idle_with_no_video_handle_and_default_audio() {
    let player = MpvPlayer::new(FakeMpvDriver::new());

    assert_eq!(player.state(), PlaybackState::Idle);
    assert_eq!(player.generation(), 0);
    assert_eq!(player.video_handle(), None);
    assert_eq!(player.volume(), 100);
    assert!(!player.is_muted());
    assert!(player.driver().commands().is_empty());
}

#[test]
fn load_transitions_to_loading_and_ready_attaches_video_handle() {
    let mut player = MpvPlayer::new(FakeMpvDriver::new());

    let gen1 = player
        .load("https://example.invalid/stream-1.m3u8")
        .expect("load should succeed");
    assert_eq!(gen1, 1);
    assert_eq!(player.generation(), 1);
    assert_eq!(player.state(), PlaybackState::Loading { generation: 1 });
    assert_eq!(player.video_handle(), None);
    assert_eq!(
        player.driver().active_url(),
        Some("https://example.invalid/stream-1.m3u8")
    );
    assert!(player
        .driver()
        .commands()
        .contains(&DriverCommand::LoadFile(
            "https://example.invalid/stream-1.m3u8".to_string()
        )));

    let accepted = player
        .on_stream_ready(gen1, 42)
        .expect("matching ready event should succeed");
    assert!(accepted);
    assert_eq!(player.state(), PlaybackState::Playing { generation: 1 });
    assert_eq!(player.video_handle(), Some(42));
}

#[test]
fn switch_stream_increments_generation_and_cancels_stale_load() {
    let mut player = MpvPlayer::new(FakeMpvDriver::new());

    let gen1 = player
        .load("https://example.invalid/stream-1.m3u8")
        .expect("first load should succeed");
    let gen2 = player
        .load("https://example.invalid/stream-2.m3u8")
        .expect("second load should succeed");

    assert!(gen2 > gen1);
    assert_eq!(player.generation(), gen2);
    assert_eq!(player.state(), PlaybackState::Loading { generation: gen2 });
    assert_eq!(player.video_handle(), None);
    assert_eq!(
        player.driver().active_url(),
        Some("https://example.invalid/stream-2.m3u8")
    );

    // Stale ready callback for gen1 must be ignored.
    let stale_accepted = player
        .on_stream_ready(gen1, 11)
        .expect("stale ready event should be ignored cleanly");
    assert!(!stale_accepted);
    assert_eq!(player.state(), PlaybackState::Loading { generation: gen2 });
    assert_eq!(player.video_handle(), None);

    // Current ready callback for gen2 must transition to Playing.
    let current_accepted = player
        .on_stream_ready(gen2, 99)
        .expect("current ready event should succeed");
    assert!(current_accepted);
    assert_eq!(player.state(), PlaybackState::Playing { generation: gen2 });
    assert_eq!(player.video_handle(), Some(99));
}

#[test]
fn pause_and_resume_toggle_state_and_send_driver_commands() {
    let mut player = MpvPlayer::new(FakeMpvDriver::new());
    let gen = player
        .load("https://example.invalid/movie.mp4")
        .expect("load should succeed");
    player
        .on_stream_ready(gen, 7)
        .expect("ready should succeed");

    player.pause().expect("pause while playing should succeed");
    assert_eq!(player.state(), PlaybackState::Paused { generation: gen });
    assert!(player
        .driver()
        .commands()
        .contains(&DriverCommand::SetPaused(true)));

    player
        .resume()
        .expect("resume while paused should succeed");
    assert_eq!(player.state(), PlaybackState::Playing { generation: gen });
    assert!(player
        .driver()
        .commands()
        .contains(&DriverCommand::SetPaused(false)));

    // Pausing when idle is rejected.
    player.stop().expect("stop should succeed");
    assert!(matches!(
        player.pause(),
        Err(MpvError::InvalidState { .. })
    ));
}

#[test]
fn seek_forwards_position_while_active_and_rejects_when_idle() {
    let mut player = MpvPlayer::new(FakeMpvDriver::new());

    assert!(matches!(
        player.seek_ms(10_000),
        Err(MpvError::InvalidState { .. })
    ));

    let gen = player
        .load("https://example.invalid/movie.mp4")
        .expect("load should succeed");
    player
        .on_stream_ready(gen, 15)
        .expect("ready should succeed");

    player
        .seek_ms(45_000)
        .expect("seek while playing should succeed");
    assert!(player
        .driver()
        .commands()
        .contains(&DriverCommand::SeekMs(45_000)));

    player.pause().expect("pause should succeed");
    player
        .seek_ms(60_000)
        .expect("seek while paused should succeed");
    assert!(player
        .driver()
        .commands()
        .contains(&DriverCommand::SeekMs(60_000)));
}

#[test]
fn volume_clamps_to_hundred_and_mute_updates_driver() {
    let mut player = MpvPlayer::new(FakeMpvDriver::new());

    player.set_volume(65).expect("set_volume should succeed");
    assert_eq!(player.volume(), 65);
    assert!(player
        .driver()
        .commands()
        .contains(&DriverCommand::SetVolume(65)));

    player
        .set_volume(200)
        .expect("over-range volume should clamp cleanly");
    assert_eq!(player.volume(), 100);
    assert!(player
        .driver()
        .commands()
        .contains(&DriverCommand::SetVolume(100)));

    player.set_muted(true).expect("mute should succeed");
    assert!(player.is_muted());
    assert!(player
        .driver()
        .commands()
        .contains(&DriverCommand::SetMuted(true)));

    player.set_muted(false).expect("unmute should succeed");
    assert!(!player.is_muted());
    assert!(player
        .driver()
        .commands()
        .contains(&DriverCommand::SetMuted(false)));
}

#[test]
fn stop_releases_video_handle_and_rejects_late_ready_event() {
    let mut player = MpvPlayer::new(FakeMpvDriver::new());
    let gen = player
        .load("https://example.invalid/live.m3u8")
        .expect("load should succeed");
    player
        .on_stream_ready(gen, 555)
        .expect("ready should succeed");
    assert_eq!(player.video_handle(), Some(555));

    player.stop().expect("stop should succeed");
    assert_eq!(player.state(), PlaybackState::Idle);
    assert_eq!(player.video_handle(), None);
    assert_eq!(player.driver().active_url(), None);
    assert!(player.driver().is_video_handle_released());
    assert!(player.driver().commands().contains(&DriverCommand::Stop));
    assert!(player
        .driver()
        .commands()
        .contains(&DriverCommand::ReleaseVideoHandle));

    // A late ready event from the stopped generation must be rejected.
    let late = player
        .on_stream_ready(gen, 555)
        .expect("late ready event should be ignored cleanly");
    assert!(!late);
    assert_eq!(player.state(), PlaybackState::Idle);
    assert_eq!(player.video_handle(), None);
}

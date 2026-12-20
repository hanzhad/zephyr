use std::sync::{Arc, Mutex};

use tvos_player::playback_core::{
    SeekPlan, SlotEndPlan, StreamResolver, StreamTimeline, pick_next_mirror, plan_seek,
    plan_slot_end,
};
use tvos_player::{
    DvrPlayerController, MpvEventKind, PlayerController, ResolvedStream, StreamCandidate,
    StreamProtocol, WatchdogAction,
};
use tvos_protocol::{
    AbrCap, ChannelSummary, ClientCommand, CommandErrorCode, ContentSource, EpgProgram,
    PlaybackMode, PlayerControlError, StepDirection,
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResolveCall {
    Channel {
        channel_id: String,
        program_id: Option<String>,
        exclude_hosts: Vec<String>,
    },
    Vod {
        content_id: String,
        episode_id: Option<String>,
        quality_cap: AbrCap,
        exclude_hosts: Vec<String>,
    },
}

struct FakeStreamResolver {
    calls: Mutex<Vec<ResolveCall>>,
    candidates: Vec<StreamCandidate>,
    fail_program_id: Option<String>,
}

impl FakeStreamResolver {
    fn new(candidates: Vec<StreamCandidate>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            candidates,
            fail_program_id: None,
        }
    }

    fn fail_on_program(mut self, program_id: &str) -> Self {
        self.fail_program_id = Some(program_id.to_owned());
        self
    }

    fn calls(&self) -> Vec<ResolveCall> {
        self.calls.lock().expect("resolver calls lock").clone()
    }
}

impl StreamResolver for FakeStreamResolver {
    fn resolve_channel_stream(
        &self,
        channel_id: &str,
        program_id: Option<&str>,
        exclude_hosts: &[String],
    ) -> Result<ResolvedStream, PlayerControlError> {
        self.calls
            .lock()
            .expect("resolver calls lock")
            .push(ResolveCall::Channel {
                channel_id: channel_id.to_owned(),
                program_id: program_id.map(str::to_owned),
                exclude_hosts: exclude_hosts.to_vec(),
            });
        if self.fail_program_id.as_deref().is_some()
            && self.fail_program_id.as_deref() == program_id
        {
            return Err(PlayerControlError {
                code: CommandErrorCode::StreamUnavailable,
                message: "simulated slot open failure".to_owned(),
            });
        }
        let picked = pick_next_mirror(&self.candidates, exclude_hosts)
            .or_else(|| self.candidates.first().cloned())
            .ok_or_else(|| PlayerControlError {
                code: CommandErrorCode::StreamUnavailable,
                message: "no candidates".to_owned(),
            })?;
        Ok(ResolvedStream {
            stream_url: picked.url,
            host: picked.host,
            protocol: StreamProtocol::Hls,
            drm_widevine: false,
            license_url: None,
            thumbnails_playlist_url: None,
            thumbnails: None,
            candidates: self.candidates.clone(),
        })
    }

    fn resolve_vod_stream(
        &self,
        content_id: &str,
        episode_id: Option<&str>,
        quality_cap: AbrCap,
        exclude_hosts: &[String],
    ) -> Result<ResolvedStream, PlayerControlError> {
        self.calls
            .lock()
            .expect("resolver calls lock")
            .push(ResolveCall::Vod {
                content_id: content_id.to_owned(),
                episode_id: episode_id.map(str::to_owned),
                quality_cap,
                exclude_hosts: exclude_hosts.to_vec(),
            });
        let picked = pick_next_mirror(&self.candidates, exclude_hosts)
            .or_else(|| self.candidates.first().cloned())
            .ok_or_else(|| PlayerControlError {
                code: CommandErrorCode::StreamUnavailable,
                message: "no candidates".to_owned(),
            })?;
        Ok(ResolvedStream {
            stream_url: picked.url,
            host: picked.host,
            protocol: StreamProtocol::Mpd,
            drm_widevine: true,
            license_url: Some("https://drm.sweet.tv/license".to_owned()),
            thumbnails_playlist_url: None,
            thumbnails: None,
            candidates: self.candidates.clone(),
        })
    }
}

fn sample_mirrors() -> Vec<StreamCandidate> {
    vec![
        StreamCandidate {
            host: "cdn1.sweet.tv".to_owned(),
            url: "https://cdn1.sweet.tv/live/101/index.m3u8".to_owned(),
        },
        StreamCandidate {
            host: "cdn2.sweet.tv".to_owned(),
            url: "https://cdn2.sweet.tv/live/101/index.m3u8".to_owned(),
        },
        StreamCandidate {
            host: "cdn3.sweet.tv".to_owned(),
            url: "https://cdn3.sweet.tv/live/101/index.m3u8".to_owned(),
        },
    ]
}

#[test]
fn stream_timeline_separates_wall_clock_epoch_from_stream_relative_seconds() {
    let slot_start = 1_700_000_000_000_i64;
    let slot_end = slot_start + 3_600_000;
    let tl = StreamTimeline::archive(slot_start, Some(slot_start), Some(slot_end));

    // Seeking 2 minutes into the archive slot must translate to 120s, NOT epoch ms
    let target_wall = slot_start + 120_000;
    assert_eq!(tl.wall_to_stream_ms(target_wall), 120_000);
    assert!((tl.wall_to_stream_secs(target_wall) - 120.0).abs() < 1e-6);

    // Translating stream-relative time-pos back yields wall-clock epoch ms
    assert_eq!(tl.stream_to_wall_ms(125_500), slot_start + 125_500);
    assert_eq!(tl.stream_secs_to_wall_ms(125.5), slot_start + 125_500);
    assert_eq!(tl.slot_duration_ms(), Some(3_600_000));

    // VOD timeline has origin 0
    let vod = StreamTimeline::vod();
    assert_eq!(vod.wall_to_stream_ms(45_000), 45_000);
    assert_eq!(vod.stream_to_wall_ms(45_000), 45_000);
    assert_eq!(vod.slot_duration_ms(), None);
}

#[test]
fn dvr_controller_sets_keep_open_yes_and_translates_seek_and_time_pos() {
    let base_ms: i64 = 1_700_000_000_000;
    let ctrl = DvrPlayerController::new_headless(base_ms).expect("create headless controller");

    // keep-open=yes must be configured on mpv handle
    assert_eq!(
        ctrl.mpv_keep_open().expect("read keep-open").as_str(),
        "yes"
    );

    ctrl.register_channels(vec![ChannelSummary {
        id: "101".to_owned(),
        number: 1,
        title: "News HD".to_owned(),
        logo_uri: "cache://logo/101.webp".to_owned(),
        archive_hours: 168,
        categories: None,
        favourite: None,
    }]);
    let prog_start = base_ms - 600_000;
    let prog_end = base_ms - 60_000;
    ctrl.register_epg(vec![EpgProgram {
        id: "5001".to_owned(),
        channel_id: "101".to_owned(),
        title: "Evening News".to_owned(),
        subtitle: None,
        start_ms: prog_start,
        end_ms: prog_end,
        poster_uri: None,
        can_archive: Some(true),
    }]);

    let resolver = Arc::new(FakeStreamResolver::new(sample_mirrors()));
    ctrl.set_stream_resolver(resolver.clone());

    // Start archive 90s into Evening News
    let start_ts = prog_start + 90_000;
    let snap = ctrl
        .execute_command(
            &ClientCommand::PlayChannel {
                tx_id: 1,
                channel_id: "101".to_owned(),
                start_timestamp_ms: Some(start_ts),
            },
            base_ms,
        )
        .expect("play archive");
    assert_eq!(snap.mode, PlaybackMode::Archive);
    assert_eq!(snap.position_ms, start_ts);
    assert!(ctrl.is_media_loaded());
    assert_eq!(
        ctrl.active_stream().expect("active stream").stream_url,
        "https://cdn1.sweet.tv/live/101/index.m3u8"
    );
    // mpv must receive stream-relative 90_000 ms, NOT wall-clock epoch ms
    assert_eq!(ctrl.mpv_stream_position_ms(), Some(90_000));
    assert_eq!(ctrl.stream_timeline().origin_wall_ms, prog_start);

    // Seek within the same EPG slot to +180s from slot start
    let target_ts = prog_start + 180_000;
    let sought = ctrl
        .execute_command(
            &ClientCommand::SeekTo {
                tx_id: 2,
                target_ms: target_ts,
            },
            base_ms + 1_000,
        )
        .expect("in-slot seek");
    assert_eq!(sought.position_ms, target_ts);
    assert_eq!(ctrl.mpv_stream_position_ms(), Some(180_000));

    // Tick without explicit reported_pos_ms reads mpv stream-relative pos (180_000 ms)
    // and translates it back to wall-clock epoch ms without overwriting epoch ms!
    let tick = ctrl.tick(base_ms + 2_000, 2_000, None, false);
    assert_eq!(tick.snapshot.position_ms, target_ts);
    assert!(tick.snapshot.position_ms > 1_600_000_000_000);

    // Verify resolver received channel_id + archive program_id
    let calls = resolver.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0],
        ResolveCall::Channel {
            channel_id: "101".to_owned(),
            program_id: Some("5001".to_owned()),
            exclude_hosts: vec![],
        }
    );
}

#[test]
fn plan_seek_and_plan_slot_end_handle_in_slot_cross_slot_and_live_rollover() {
    let base_ms: i64 = 1_700_000_000_000;
    let p1 = EpgProgram {
        id: "p1".to_owned(),
        channel_id: "101".to_owned(),
        title: "Slot 1".to_owned(),
        subtitle: None,
        start_ms: base_ms - 600_000,
        end_ms: base_ms - 300_000,
        poster_uri: None,
        can_archive: Some(true),
    };
    let p2 = EpgProgram {
        id: "p2".to_owned(),
        channel_id: "101".to_owned(),
        title: "Slot 2".to_owned(),
        subtitle: None,
        start_ms: base_ms - 300_000,
        end_ms: base_ms + 300_000,
        poster_uri: None,
        can_archive: Some(true),
    };

    let tl_p1 = StreamTimeline::archive(p1.start_ms, Some(p1.start_ms), Some(p1.end_ms));

    // In-slot seek inside p1
    assert_eq!(
        plan_seek(
            PlaybackMode::Archive,
            Some("p1"),
            &tl_p1,
            p1.start_ms + 45_000,
            base_ms,
            Some(&p1),
        ),
        SeekPlan::InStream {
            target_wall_ms: p1.start_ms + 45_000,
            stream_offset_ms: 45_000,
        }
    );

    // Cross-slot seek into p2
    assert_eq!(
        plan_seek(
            PlaybackMode::Archive,
            Some("p1"),
            &tl_p1,
            p2.start_ms + 30_000,
            base_ms,
            Some(&p2),
        ),
        SeekPlan::OpenArchiveSlot {
            program_id: Some("p2".to_owned()),
            slot_start_ms: p2.start_ms,
            slot_end_ms: Some(p2.end_ms),
            target_wall_ms: p2.start_ms + 30_000,
            stream_offset_ms: 30_000,
        }
    );

    // Seek near live edge snaps to Live
    assert_eq!(
        plan_seek(
            PlaybackMode::Archive,
            Some("p1"),
            &tl_p1,
            base_ms - 1_000,
            base_ms,
            Some(&p2),
        ),
        SeekPlan::SwitchToLive {
            live_edge_ms: base_ms,
        }
    );

    // Natural EOF near end of p1 rolls over to p2
    assert_eq!(
        plan_slot_end(
            PlaybackMode::Archive,
            p1.end_ms - 5_000,
            base_ms,
            &tl_p1,
            Some(&p2),
            true,
        ),
        SlotEndPlan::RolloverToArchive {
            program_id: "p2".to_owned(),
            slot_start_ms: p2.start_ms,
            slot_end_ms: p2.end_ms,
        }
    );

    // Truncated mid-slot EOF does NOT roll over (leaves it for watchdog failover)
    assert_eq!(
        plan_slot_end(
            PlaybackMode::Archive,
            p1.start_ms + 30_000,
            base_ms,
            &tl_p1,
            Some(&p2),
            true,
        ),
        SlotEndPlan::None
    );

    // Natural EOF at live edge rolls over to Live
    let tl_near_live = StreamTimeline::archive(base_ms - 300_000, Some(base_ms - 300_000), Some(base_ms));
    assert_eq!(
        plan_slot_end(
            PlaybackMode::Archive,
            base_ms - 2_000,
            base_ms,
            &tl_near_live,
            None,
            true,
        ),
        SlotEndPlan::RolloverToLive {
            live_edge_ms: base_ms,
        }
    );
}

#[test]
fn dvr_controller_handles_end_file_error_stall_watchdog_mirror_failover_and_slot_rollover() {
    let base_ms: i64 = 1_700_000_000_000;
    let ctrl = DvrPlayerController::new_headless(base_ms).expect("create headless controller");
    let resolver = Arc::new(FakeStreamResolver::new(sample_mirrors()));
    ctrl.set_stream_resolver(resolver.clone());

    let p1 = EpgProgram {
        id: "7001".to_owned(),
        channel_id: "101".to_owned(),
        title: "Archive Part 1".to_owned(),
        subtitle: None,
        start_ms: base_ms - 600_000,
        end_ms: base_ms - 300_000,
        poster_uri: None,
        can_archive: Some(true),
    };
    let p2 = EpgProgram {
        id: "7002".to_owned(),
        channel_id: "101".to_owned(),
        title: "Archive Part 2".to_owned(),
        subtitle: None,
        start_ms: base_ms - 300_000,
        end_ms: base_ms + 300_000,
        poster_uri: None,
        can_archive: Some(true),
    };
    ctrl.register_epg(vec![p1.clone(), p2.clone()]);

    ctrl.execute_command(
        &ClientCommand::PlayChannel {
            tx_id: 1,
            channel_id: "101".to_owned(),
            start_timestamp_ms: Some(p1.start_ms + 10_000),
        },
        base_ms,
    )
    .expect("play p1");

    // 1. PlaybackRestart event clears startup grace & marks AV started
    let start_tick = ctrl.tick_with_events(
        base_ms + 1_000,
        1_000,
        Some(p1.start_ms + 11_000),
        false,
        &[MpvEventKind::PlaybackRestart],
    );
    assert_eq!(start_tick.watchdog.action, WatchdogAction::Ok);

    // 2. EndFile error mid-slot triggers mirror failover from cdn1 -> cdn2
    let err_tick = ctrl.tick_with_events(
        base_ms + 2_000,
        2_000,
        Some(p1.start_ms + 11_000),
        false,
        &[MpvEventKind::EndFile {
            reason: 4,
            error: -13,
        }],
    );
    assert_eq!(err_tick.watchdog.action, WatchdogAction::Failover);
    assert_eq!(
        err_tick.failover_url.as_deref(),
        Some("https://cdn2.sweet.tv/live/101/index.m3u8")
    );
    assert!(ctrl.excluded_hosts().contains(&"cdn1.sweet.tv".to_owned()));
    assert_eq!(
        ctrl.active_stream().expect("active stream").host,
        "cdn2.sweet.tv"
    );

    // 3. Stall timeout (>= 8s after failover cooldown >= 6s) fails over cdn2 -> cdn3
    let stall_tick = ctrl.tick_with_events(
        base_ms + 12_000,
        12_000,
        Some(p1.start_ms + 11_000),
        false,
        &[],
    );
    assert_eq!(stall_tick.watchdog.action, WatchdogAction::Failover);
    assert_eq!(
        stall_tick.failover_url.as_deref(),
        Some("https://cdn3.sweet.tv/live/101/index.m3u8")
    );
    assert!(ctrl.excluded_hosts().contains(&"cdn2.sweet.tv".to_owned()));

    // 4. Natural EOF near end of p1 rolls over to p2 (NOT a failover!)
    let eof_tick = ctrl.tick_with_events(
        base_ms + 20_000,
        20_000,
        Some(p1.end_ms - 2_000),
        false,
        &[MpvEventKind::EndFile {
            reason: 0,
            error: 0,
        }],
    );
    assert_eq!(eof_tick.rolled_over_program_id.as_deref(), Some("7002"));
    assert_eq!(eof_tick.snapshot.program_id.as_deref(), Some("7002"));
    assert_eq!(eof_tick.snapshot.position_ms, p2.start_ms);
    assert_eq!(eof_tick.watchdog.action, WatchdogAction::Ok);
}

#[test]
fn play_content_resolves_vod_stream_and_calls_load_url() {
    let base_ms: i64 = 1_700_000_000_000;
    let ctrl = DvrPlayerController::new_headless(base_ms).expect("create headless controller");
    let resolver = Arc::new(FakeStreamResolver::new(vec![StreamCandidate {
        host: "vod-edge.sweet.tv".to_owned(),
        url: "https://vod-edge.sweet.tv/vod/503/manifest.mpd".to_owned(),
    }]));
    ctrl.set_stream_resolver(resolver.clone());

    let snap = ctrl
        .execute_command(
            &ClientCommand::PlayContent {
                tx_id: 1,
                source: ContentSource::Vod,
                content_id: "503".to_owned(),
                episode_id: Some("1002".to_owned()),
                start_offset_ms: Some(30_000),
            },
            base_ms,
        )
        .expect("play vod");

    assert_eq!(snap.mode, PlaybackMode::Vod);
    assert_eq!(snap.position_ms, 30_000);
    assert_eq!(snap.drm_protected, Some(true));
    assert!(ctrl.is_media_loaded());
    assert_eq!(ctrl.mpv_stream_position_ms(), Some(30_000));
    assert_eq!(
        ctrl.active_stream().expect("vod stream").stream_url,
        "https://vod-edge.sweet.tv/vod/503/manifest.mpd"
    );
    assert_eq!(
        resolver.calls(),
        vec![ResolveCall::Vod {
            content_id: "503".to_owned(),
            episode_id: Some("1002".to_owned()),
            quality_cap: AbrCap::P1080,
            exclude_hosts: vec![],
        }]
    );
}

#[test]
fn step_program_next_from_archive_without_next_program_switches_to_live_stream_and_timeline() {
    let base_ms: i64 = 1_700_000_000_000;
    let ctrl = DvrPlayerController::new_headless(base_ms).expect("create headless controller");
    let resolver = Arc::new(FakeStreamResolver::new(sample_mirrors()));
    ctrl.set_stream_resolver(resolver.clone());

    let p1 = EpgProgram {
        id: "8001".to_owned(),
        channel_id: "101".to_owned(),
        title: "Last Archived Show".to_owned(),
        subtitle: None,
        start_ms: base_ms - 600_000,
        end_ms: base_ms - 60_000,
        poster_uri: None,
        can_archive: Some(true),
    };
    ctrl.register_epg(vec![p1.clone()]);

    ctrl.execute_command(
        &ClientCommand::PlayChannel {
            tx_id: 1,
            channel_id: "101".to_owned(),
            start_timestamp_ms: Some(p1.start_ms + 30_000),
        },
        base_ms,
    )
    .expect("play archive");

    let live_edge_ms = base_ms + 1_000;
    let snap = ctrl
        .execute_command(
            &ClientCommand::StepProgram {
                tx_id: 2,
                direction: StepDirection::Next,
            },
            live_edge_ms,
        )
        .expect("step next to live");

    assert_eq!(snap.mode, PlaybackMode::Live);
    assert_eq!(ctrl.stream_timeline(), StreamTimeline::live(live_edge_ms));
    assert_eq!(
        resolver.calls().last(),
        Some(&ResolveCall::Channel {
            channel_id: "101".to_owned(),
            program_id: None,
            exclude_hosts: vec![],
        })
    );
}

#[test]
fn epgless_archive_triggers_mirror_failover_on_end_file_error() {
    let base_ms: i64 = 1_700_000_000_000;
    let ctrl = DvrPlayerController::new_headless(base_ms).expect("create headless controller");
    let resolver = Arc::new(FakeStreamResolver::new(sample_mirrors()));
    ctrl.set_stream_resolver(resolver);

    let archive_pos = base_ms - 300_000;
    let snap = ctrl
        .execute_command(
            &ClientCommand::PlayChannel {
                tx_id: 1,
                channel_id: "101".to_owned(),
                start_timestamp_ms: Some(archive_pos),
            },
            base_ms,
        )
        .expect("play epgless archive");
    assert_eq!(snap.mode, PlaybackMode::Archive);
    assert_eq!(ctrl.stream_timeline().slot_duration_ms(), None);

    let start_tick = ctrl.tick_with_events(
        base_ms + 1_000,
        1_000,
        Some(archive_pos + 1_000),
        false,
        &[MpvEventKind::PlaybackRestart],
    );
    assert_eq!(start_tick.watchdog.action, WatchdogAction::Ok);

    let err_tick = ctrl.tick_with_events(
        base_ms + 2_000,
        2_000,
        Some(archive_pos + 1_000),
        false,
        &[MpvEventKind::EndFile {
            reason: 4,
            error: -13,
        }],
    );
    assert_eq!(err_tick.watchdog.action, WatchdogAction::Failover);
    assert!(err_tick.failover_url.is_some());
    assert_eq!(
        err_tick.failover_url.as_deref(),
        Some("https://cdn2.sweet.tv/live/101/index.m3u8")
    );
}

#[test]
fn failed_seek_to_archive_slot_preserves_previous_stream_timeline() {
    let base_ms: i64 = 1_700_000_000_000;
    let ctrl = DvrPlayerController::new_headless(base_ms).expect("create headless controller");
    let resolver = Arc::new(FakeStreamResolver::new(sample_mirrors()).fail_on_program("7002"));
    ctrl.set_stream_resolver(resolver);

    let p1 = EpgProgram {
        id: "7001".to_owned(),
        channel_id: "101".to_owned(),
        title: "Archive Part 1".to_owned(),
        subtitle: None,
        start_ms: base_ms - 600_000,
        end_ms: base_ms - 300_000,
        poster_uri: None,
        can_archive: Some(true),
    };
    let p2 = EpgProgram {
        id: "7002".to_owned(),
        channel_id: "101".to_owned(),
        title: "Archive Part 2".to_owned(),
        subtitle: None,
        start_ms: base_ms - 300_000,
        end_ms: base_ms - 60_000,
        poster_uri: None,
        can_archive: Some(true),
    };
    ctrl.register_epg(vec![p1.clone(), p2.clone()]);

    ctrl.execute_command(
        &ClientCommand::PlayChannel {
            tx_id: 1,
            channel_id: "101".to_owned(),
            start_timestamp_ms: Some(p1.start_ms + 10_000),
        },
        base_ms,
    )
    .expect("play p1");
    assert_eq!(ctrl.stream_timeline().origin_wall_ms, p1.start_ms);

    let err = ctrl
        .execute_command(
            &ClientCommand::SeekTo {
                tx_id: 2,
                target_ms: p2.start_ms + 10_000,
            },
            base_ms + 1_000,
        )
        .expect_err("seek into unavailable p2 must fail");
    assert_eq!(err.code, CommandErrorCode::StreamUnavailable);
    assert_eq!(ctrl.stream_timeline().origin_wall_ms, p1.start_ms);
}

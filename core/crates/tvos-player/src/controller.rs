use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tvos_protocol::{
    AbrCap, ChannelSummary, ClientCommand, CommandErrorCode, ContentSource, EpgProgram,
    LIVE_EDGE_SNAP_THRESHOLD_MS, PlaybackMode, PlayerControlError, PlayerController,
    PlayerSnapshot, SourceApp, StepDirection, TimelineWindow, VodCatalogItem,
    compute_live_edge_ms, find_programs_at_position,
};

use crate::drm::WvDecrypter;
use crate::mpv::{MpvConfig, MpvEngine, MpvError, MpvEventKind};
use crate::plane::{DrmVideoPlane, HeadlessPlaneBackend, PipGeometry, PlaneMode};
use crate::playback_core::{
    ResolvedStream, SeekCoalescer, SeekDirection, SeekPlan, SlotEndPlan, StreamResolver,
    StreamTimeline, WatchdogAction, WatchdogDecision, WatchdogState, evaluate_live_edge_reset,
    pick_next_mirror, plan_seek, plan_slot_end,
};

const MPV_END_FILE_REASON_EOF: i32 = 0;
const MPV_END_FILE_REASON_ERROR: i32 = 4;
const MAX_MPV_EVENTS_PER_TICK: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct TickOutcome {
    pub snapshot: PlayerSnapshot,
    pub coalesced_seek_delta_sec: Option<i64>,
    pub transitioned_to_live: bool,
    pub watchdog: WatchdogDecision,
    pub rolled_over_program_id: Option<String>,
    pub failover_url: Option<String>,
}

struct ControllerInner {
    snapshot: PlayerSnapshot,
    mpv: MpvEngine,
    coalescer: SeekCoalescer,
    watchdog: WatchdogState,
    system_quality_cap: AbrCap,
    channels: Vec<ChannelSummary>,
    epg_programs: Vec<EpgProgram>,
    contents: HashMap<String, VodCatalogItem>,
    drm: Option<WvDecrypter>,
    excluded_hosts: Vec<String>,
    last_mono_ms: i64,
    resolver: Option<Arc<dyn StreamResolver>>,
    stream_headers: Vec<(String, String)>,
    timeline: StreamTimeline,
    active_stream: Option<ResolvedStream>,
}

pub struct DvrPlayerController {
    inner: Mutex<ControllerInner>,
    plane: Arc<dyn DrmVideoPlane>,
}

impl DvrPlayerController {
    pub fn new(
        mpv_config: MpvConfig,
        plane: Arc<dyn DrmVideoPlane>,
        now_ms: i64,
    ) -> Result<Self, MpvError> {
        let base_cap = mpv_config.base_quality_cap;
        let mpv = MpvEngine::new(mpv_config)?;
        mpv.set_property_string("keep-open", "yes")?;
        let mut snapshot = PlayerSnapshot::idle(now_ms);
        snapshot.volume = Some(100);
        snapshot.muted = Some(false);
        snapshot.abr_cap = Some(base_cap);
        snapshot.drm_protected = Some(false);

        Ok(Self {
            inner: Mutex::new(ControllerInner {
                snapshot,
                mpv,
                coalescer: SeekCoalescer::default(),
                watchdog: WatchdogState::new(0),
                system_quality_cap: base_cap,
                channels: Vec::new(),
                epg_programs: Vec::new(),
                contents: HashMap::new(),
                drm: None,
                excluded_hosts: Vec::new(),
                last_mono_ms: 0,
                resolver: None,
                stream_headers: Vec::new(),
                timeline: StreamTimeline::vod(),
                active_stream: None,
            }),
            plane,
        })
    }

    pub fn new_headless(now_ms: i64) -> Result<Self, MpvError> {
        Self::new(
            MpvConfig::headless(),
            Arc::new(HeadlessPlaneBackend::new()),
            now_ms,
        )
    }

    pub fn register_channels(&self, channels: Vec<ChannelSummary>) {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        inner.channels = channels;
    }

    pub fn register_epg(&self, programs: Vec<EpgProgram>) {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        inner.epg_programs = programs;
    }

    pub fn register_content(&self, item: VodCatalogItem) {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        inner.contents.insert(item.id.clone(), item);
    }

    pub fn set_system_quality_cap(&self, cap: AbrCap) -> Result<PlayerSnapshot, PlayerControlError> {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        inner.system_quality_cap = cap;
        inner
            .mpv
            .set_base_quality_cap(cap)
            .map_err(mpv_to_control_err)?;
        inner.snapshot.abr_cap = Some(inner.mpv.abr_cap());
        Ok(inner.snapshot.clone())
    }

    pub fn set_pip_mode(
        &self,
        pip: bool,
        geometry: Option<PipGeometry>,
    ) -> Result<PlaneMode, PlayerControlError> {
        let inner = self.inner.lock().expect("controller mutex poisoned");
        if inner.snapshot.mode == PlaybackMode::Idle {
            self.plane.hide().map_err(plane_to_control_err)?;
            return Ok(self.plane.state());
        }
        if pip {
            let geom = geometry.unwrap_or(PipGeometry::DEFAULT_1080P);
            self.plane.set_pip(geom).map_err(plane_to_control_err)?;
        } else {
            self.plane.set_fullscreen().map_err(plane_to_control_err)?;
        }
        Ok(self.plane.state())
    }

    pub fn hide_plane(&self) -> Result<(), PlayerControlError> {
        self.plane.hide().map_err(plane_to_control_err)
    }

    pub fn plane_state(&self) -> PlaneMode {
        self.plane.state()
    }

    pub fn single_decoder_poster_only(&self) -> bool {
        self.plane.single_decoder_poster_only()
    }

    pub fn mpv_speed(&self) -> f64 {
        self.inner
            .lock()
            .expect("controller mutex poisoned")
            .mpv
            .speed()
    }

    pub fn mpv_abr_cap(&self) -> AbrCap {
        self.inner
            .lock()
            .expect("controller mutex poisoned")
            .mpv
            .abr_cap()
    }

    pub fn mpv_high_speed_offload(&self) -> bool {
        self.inner
            .lock()
            .expect("controller mutex poisoned")
            .mpv
            .high_speed_offload()
    }

    pub fn mpv_audio_filter(&self) -> String {
        self.inner
            .lock()
            .expect("controller mutex poisoned")
            .mpv
            .active_audio_filter()
            .to_owned()
    }

    pub fn attach_test_drm(&self, key: &[u8], iv: &[u8]) -> Result<(), PlayerControlError> {
        let mut dec = WvDecrypter::new_test_decryptor()?;
        dec.set_key_iv(key, iv)?;
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        inner.drm = Some(dec);
        inner.snapshot.drm_protected = Some(true);
        Ok(())
    }

    pub fn decrypt_drm_buffer(&self, input: &[u8]) -> Result<Vec<u8>, PlayerControlError> {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        let dec = inner.drm.as_mut().ok_or_else(|| PlayerControlError {
            code: CommandErrorCode::DrmFailed,
            message: "no DRM decryptor attached".to_owned(),
        })?;
        dec.decrypt(input).map_err(Into::into)
    }

    pub fn push_dpad_seek(&self, direction: SeekDirection, now_mono_ms: i64) -> i64 {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        let is_vod = inner.snapshot.mode == PlaybackMode::Vod;
        inner.coalescer.push(direction, now_mono_ms, is_vod)
    }

    pub fn notify_av_started(&self, now_mono_ms: i64) {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        inner.watchdog.notify_av_started(now_mono_ms);
    }

    pub fn excluded_hosts(&self) -> Vec<String> {
        self.inner
            .lock()
            .expect("controller mutex poisoned")
            .excluded_hosts
            .clone()
    }

    pub fn record_failed_host(&self, host: &str) {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        record_failed_host_inner(&mut inner, host);
    }

    pub fn set_stream_resolver(&self, resolver: Arc<dyn StreamResolver>) {
        self.inner.lock().expect("controller mutex poisoned").resolver = Some(resolver);
    }
    pub fn set_stream_headers(&self, headers: Vec<(String, String)>) {
        self.inner.lock().expect("controller mutex poisoned").stream_headers = headers;
    }
    pub fn active_stream(&self) -> Option<ResolvedStream> {
        self.inner.lock().expect("controller mutex poisoned").active_stream.clone()
    }
    pub fn stream_timeline(&self) -> StreamTimeline {
        self.inner.lock().expect("controller mutex poisoned").timeline
    }
    pub fn mpv_stream_position_ms(&self) -> Option<i64> {
        self.inner.lock().expect("controller mutex poisoned").mpv.position_ms()
    }
    pub fn mpv_keep_open(&self) -> Result<String, PlayerControlError> {
        self.inner.lock().expect("controller mutex poisoned").mpv.get_string_property("keep-open").map_err(mpv_to_control_err)
    }
    pub fn is_media_loaded(&self) -> bool {
        self.inner.lock().expect("controller mutex poisoned").mpv.is_media_loaded()
    }

    pub fn tick(
        &self,
        wall_now_ms: i64,
        mono_now_ms: i64,
        reported_pos_ms: Option<i64>,
        ended: bool,
    ) -> TickOutcome {
        self.tick_with_events(wall_now_ms, mono_now_ms, reported_pos_ms, ended, &[])
    }

    pub fn tick_with_events(
        &self,
        wall_now_ms: i64,
        mono_now_ms: i64,
        reported_pos_ms: Option<i64>,
        ended: bool,
        injected_events: &[MpvEventKind],
    ) -> TickOutcome {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        inner.last_mono_ms = mono_now_ms;

        if inner.snapshot.mode == PlaybackMode::Idle {
            return TickOutcome {
                snapshot: inner.snapshot.clone(),
                coalesced_seek_delta_sec: None,
                transitioned_to_live: false,
                watchdog: WatchdogDecision {
                    action: WatchdogAction::Ok,
                    resume_pos_ms: 0,
                    failover_count: 0,
                },
                rolled_over_program_id: None,
                failover_url: None,
            };
        }

        let mut mpv_eof = false;
        let mut mpv_error = false;
        for _ in 0..MAX_MPV_EVENTS_PER_TICK {
            let ev = inner.mpv.poll_event();
            if ev == MpvEventKind::None {
                break;
            }
            handle_mpv_event(&mut inner, ev, mono_now_ms, &mut mpv_eof, &mut mpv_error);
        }
        for &ev in injected_events {
            handle_mpv_event(&mut inner, ev, mono_now_ms, &mut mpv_eof, &mut mpv_error);
        }

        let delta_sec = inner.coalescer.flush(mono_now_ms, false);
        if let Some(sec) = delta_sec
            && sec != 0
            && inner.snapshot.window.seekable
        {
            let target_ms = inner.snapshot.position_ms + sec * 1000;
            let _ = apply_seek_internal(&mut inner, target_ms, wall_now_ms, mono_now_ms);
        } else if let Some(pos) = reported_pos_ms {
            if inner.snapshot.mode == PlaybackMode::Vod {
                inner.snapshot.position_ms = pos.max(0);
            } else if pos >= inner.snapshot.window.min_seek_ms {
                inner.snapshot.position_ms = pos;
            } else {
                inner.snapshot.position_ms = inner.timeline.stream_to_wall_ms(pos);
            }
        } else if let Some(mpv_pos_ms) = inner.mpv.position_ms() {
            inner.snapshot.position_ms = inner.timeline.stream_to_wall_ms(mpv_pos_ms);
        }

        if matches!(
            inner.snapshot.mode,
            PlaybackMode::Live | PlaybackMode::Archive
        ) {
            let live_edge =
                compute_live_edge_ms(&inner.snapshot, inner.snapshot.server_time_ms, wall_now_ms)
                    .max(wall_now_ms);
            inner.snapshot.window.max_seek_ms = live_edge;
            if inner.snapshot.mode == PlaybackMode::Live && !inner.snapshot.paused {
                inner.snapshot.position_ms = live_edge;
            }
        }

        inner.snapshot.server_time_ms = inner.snapshot.server_time_ms.max(wall_now_ms);

        let live_edge_ms = inner.snapshot.window.max_seek_ms;
        let reset = evaluate_live_edge_reset(
            inner.snapshot.mode,
            inner.snapshot.paused,
            inner.snapshot.speed,
            inner.snapshot.position_ms,
            live_edge_ms,
            inner.snapshot.abr_cap.unwrap_or(inner.system_quality_cap),
            inner.system_quality_cap,
        );

        let mut transitioned_to_live = reset.transitioned_to_live;
        if reset.transitioned_to_live {
            inner.snapshot.mode = reset.mode;
            inner.snapshot.speed = reset.speed;
            inner.snapshot.abr_cap = Some(reset.abr_cap);
            inner.snapshot.position_ms = live_edge_ms;
            inner.timeline = StreamTimeline::live(live_edge_ms);
            inner.mpv.clear_seek_position();
            let _ = inner.mpv.set_speed(reset.speed);
            if let Some(ch_id) = inner.snapshot.channel_id.clone() {
                let _ = load_channel_stream(&mut inner, &ch_id, None, None);
            }
        }

        let mut rolled_over_program_id: Option<String> = None;
        if inner.snapshot.mode == PlaybackMode::Archive {
            let next_prog = find_programs_at_position(&inner.epg_programs, inner.snapshot.channel_id.as_deref(), inner.snapshot.position_ms).next_program;
            match plan_slot_end(inner.snapshot.mode, inner.snapshot.position_ms, live_edge_ms, &inner.timeline, next_prog.as_ref(), ended || mpv_eof) {
                SlotEndPlan::RolloverToArchive { program_id, slot_start_ms, slot_end_ms } => {
                    inner.timeline = StreamTimeline::archive(slot_start_ms, Some(slot_start_ms), Some(slot_end_ms));
                    inner.snapshot.position_ms = slot_start_ms;
                    inner.snapshot.program_id = Some(program_id.clone());
                    if let Some(next) = next_prog {
                        inner.snapshot.title = Some(next.title);
                        if next.poster_uri.is_some() { inner.snapshot.poster_uri = next.poster_uri; }
                    }
                    if let Some(ch_id) = inner.snapshot.channel_id.clone() {
                        let _ = load_channel_stream(&mut inner, &ch_id, Some(program_id.as_str()), Some(0));
                    }
                    inner.watchdog.notify_seek(0, mono_now_ms);
                    rolled_over_program_id = Some(program_id);
                }
                SlotEndPlan::RolloverToLive { live_edge_ms } => {
                    inner.snapshot.mode = PlaybackMode::Live;
                    inner.snapshot.speed = 1.0;
                    inner.snapshot.abr_cap = Some(inner.system_quality_cap);
                    inner.snapshot.position_ms = live_edge_ms;
                    inner.timeline = StreamTimeline::live(live_edge_ms);
                    inner.mpv.clear_seek_position();
                    let _ = inner.mpv.set_speed(1.0);
                    if let Some(ch_id) = inner.snapshot.channel_id.clone() {
                        let _ = load_channel_stream(&mut inner, &ch_id, None, None);
                    }
                    transitioned_to_live = true;
                    rolled_over_program_id = inner.snapshot.program_id.clone();
                }
                SlotEndPlan::None => {}
            }
        }

        let expected_dur_ms = match inner.snapshot.mode {
            PlaybackMode::Vod => inner.snapshot.window.max_seek_ms.max(0),
            PlaybackMode::Archive => inner.timeline.slot_duration_ms().unwrap_or_else(|| {
                (inner.snapshot.window.max_seek_ms - inner.snapshot.window.min_seek_ms).max(0)
            }),
            _ => 0,
        };

        let watchdog_pos_ms = match inner.snapshot.mode {
            PlaybackMode::Archive if inner.timeline.slot_duration_ms().is_some() => {
                inner.timeline.wall_to_stream_ms(inner.snapshot.position_ms)
            }
            _ => inner.snapshot.position_ms,
        };
        let paused = inner.snapshot.paused;
        let effective_ended = if rolled_over_program_id.is_some() || transitioned_to_live {
            false
        } else {
            ended || mpv_eof || mpv_error
        };
        let wd = inner.watchdog.evaluate(
            watchdog_pos_ms,
            mono_now_ms,
            paused,
            effective_ended,
            expected_dur_ms,
        );

        let failover_url = if wd.action == WatchdogAction::Failover {
            perform_mirror_failover(&mut inner)
        } else {
            None
        };

        TickOutcome {
            snapshot: inner.snapshot.clone(),
            coalesced_seek_delta_sec: delta_sec,
            transitioned_to_live,
            watchdog: wd,
            rolled_over_program_id,
            failover_url,
        }
    }
}

impl PlayerController for DvrPlayerController {
    fn snapshot(&self) -> PlayerSnapshot {
        self.inner
            .lock()
            .expect("controller mutex poisoned")
            .snapshot
            .clone()
    }

    fn set_paused(&self, paused: bool, now_ms: i64) -> Result<PlayerSnapshot, PlayerControlError> {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        if inner.snapshot.mode == PlaybackMode::Idle {
            return Err(PlayerControlError {
                code: CommandErrorCode::InvalidCommand,
                message: "cannot pause or resume while player is idle".to_owned(),
            });
        }
        inner.mpv.set_paused(paused).map_err(mpv_to_control_err)?;
        inner.snapshot.paused = paused;
        inner.snapshot.server_time_ms = inner.snapshot.server_time_ms.max(now_ms);
        Ok(inner.snapshot.clone())
    }

    fn execute_command(
        &self,
        cmd: &ClientCommand,
        now_ms: i64,
    ) -> Result<PlayerSnapshot, PlayerControlError> {
        let mut inner = self.inner.lock().expect("controller mutex poisoned");
        match cmd {
            ClientCommand::PlayChannel {
                tx_id,
                channel_id,
                start_timestamp_ms,
            } => {
                if channel_id.trim().is_empty() {
                    return Err(PlayerControlError {
                        code: CommandErrorCode::InvalidCommand,
                        message: "channelId must not be empty".to_owned(),
                    });
                }

                let ch_opt = if inner.channels.is_empty() {
                    None
                } else {
                    let found = inner
                        .channels
                        .iter()
                        .find(|c| c.id == *channel_id)
                        .cloned()
                        .ok_or_else(|| PlayerControlError {
                            code: CommandErrorCode::StreamUnavailable,
                            message: format!("channel not found: {channel_id}"),
                        })?;
                    Some(found)
                };

                let archive_hours = ch_opt.as_ref().map_or(168, |c| c.archive_hours);
                let seekable = archive_hours > 0;
                let min_seek_ms = if seekable {
                    now_ms - i64::from(archive_hours) * 3_600_000
                } else {
                    now_ms
                };
                let live_edge_ms = now_ms;

                let (mode, target_pos) = if let Some(ts) = start_timestamp_ms {
                    if !seekable || *ts < min_seek_ms || *ts > live_edge_ms {
                        return Err(PlayerControlError {
                            code: CommandErrorCode::OutOfWindow,
                            message: "requested archive timestamp is outside DVR window".to_owned(),
                        });
                    }
                    if live_edge_ms - *ts <= LIVE_EDGE_SNAP_THRESHOLD_MS {
                        (PlaybackMode::Live, live_edge_ms)
                    } else {
                        (PlaybackMode::Archive, *ts)
                    }
                } else {
                    (PlaybackMode::Live, live_edge_ms)
                };

                self.plane.set_fullscreen().map_err(plane_to_control_err)?;
                let base_cap = inner.system_quality_cap;
                inner.mpv.reset_session();
                inner
                    .mpv
                    .set_base_quality_cap(base_cap)
                    .map_err(mpv_to_control_err)?;
                inner.mpv.set_speed(1.0).map_err(mpv_to_control_err)?;
                inner.mpv.set_paused(false).map_err(mpv_to_control_err)?;

                let prog = find_programs_at_position(&inner.epg_programs, Some(channel_id), target_pos)
                    .current_program;

                inner.timeline = match mode {
                    PlaybackMode::Live => StreamTimeline::live(live_edge_ms),
                    PlaybackMode::Archive => match &prog {
                        Some(p) => StreamTimeline::archive(p.start_ms, Some(p.start_ms), Some(p.end_ms)),
                        None => StreamTimeline::archive(target_pos, None, None),
                    },
                    _ => StreamTimeline::vod(),
                };
                inner.active_stream = None;
                inner.excluded_hosts.clear();

                let start_stream_ms = (mode == PlaybackMode::Archive).then(|| inner.timeline.wall_to_stream_ms(target_pos));
                let archive_prog_id = (mode == PlaybackMode::Archive).then(|| prog.as_ref().map(|p| p.id.as_str())).flatten();
                let drm_flag = load_channel_stream(&mut inner, channel_id, archive_prog_id, start_stream_ms)?.unwrap_or(true);

                inner.snapshot.mode = mode;
                inner.snapshot.channel_id = Some(channel_id.clone());
                inner.snapshot.content_id = None;
                inner.snapshot.episode_id = None;
                inner.snapshot.source_app = Some(SourceApp::default_tv());
                inner.snapshot.program_id = prog.as_ref().map(|p| p.id.clone());
                inner.snapshot.title = prog
                    .as_ref()
                    .map(|p| p.title.clone())
                    .or_else(|| ch_opt.as_ref().map(|c| c.title.clone()));
                inner.snapshot.poster_uri = prog
                    .as_ref()
                    .and_then(|p| p.poster_uri.clone())
                    .or_else(|| ch_opt.as_ref().map(|c| c.logo_uri.clone()));
                inner.snapshot.paused = false;
                inner.snapshot.speed = 1.0;
                inner.snapshot.position_ms = target_pos;
                inner.snapshot.buffered_ahead_ms = 12_000;
                inner.snapshot.window = TimelineWindow {
                    min_seek_ms,
                    max_seek_ms: live_edge_ms,
                    seekable,
                };
                inner.snapshot.abr_cap = Some(inner.mpv.abr_cap());
                inner.snapshot.drm_protected = Some(drm_flag);
                inner.snapshot.ack_tx(*tx_id, now_ms);

                inner.coalescer.reset();
                inner.watchdog = WatchdogState::new(inner.last_mono_ms);
                if start_stream_ms.is_some_and(|ms| ms > 0) {
                    inner.watchdog.set_initial_seek_pending(true);
                }

                Ok(inner.snapshot.clone())
            }
            ClientCommand::PlayContent {
                tx_id,
                source,
                content_id,
                episode_id,
                start_offset_ms,
            } => {
                if content_id.trim().is_empty() {
                    return Err(PlayerControlError {
                        code: CommandErrorCode::InvalidCommand,
                        message: "contentId must not be empty".to_owned(),
                    });
                }

                let (title, poster_uri, duration_ms, seekable, resolved_ep) =
                    if let Some(item) = inner.contents.get(content_id).cloned() {
                        let ep: Option<tvos_protocol::VodEpisode> = if let Some(ep_id) = episode_id {
                            Some(
                                item.seasons
                                    .as_ref()
                                    .and_then(|ss| {
                                        ss.iter()
                                            .flat_map(|s| s.episodes.iter())
                                            .find(|e| &e.id == ep_id)
                                            .cloned()
                                    })
                                    .ok_or_else(|| PlayerControlError {
                                        code: CommandErrorCode::StreamUnavailable,
                                        message: format!("episode not found: {ep_id}"),
                                    })?,
                            )
                        } else if let Some(seasons) = item.seasons.as_ref().filter(|ss| !ss.is_empty()) {
                            let found = seasons
                                .iter()
                                .flat_map(|s| s.episodes.iter())
                                .find(|e| e.coming_soon != Some(true) && e.duration_ms > 0)
                                .cloned()
                                .ok_or_else(|| PlayerControlError {
                                    code: CommandErrorCode::StreamUnavailable,
                                    message: format!(
                                        "no playable episodes available for {}",
                                        item.title
                                    ),
                                })?;
                            Some(found)
                        } else {
                            None
                        };
                        if ep.as_ref().is_some_and(|e| e.coming_soon == Some(true) || e.duration_ms <= 0) {
                            return Err(PlayerControlError {
                                code: CommandErrorCode::StreamUnavailable,
                                message: "episode is unreleased".to_owned(),
                            });
                        }
                        let dur = ep
                            .as_ref()
                            .map(|e| e.duration_ms)
                            .or(item.duration_ms)
                            .unwrap_or(if item.is_live == Some(true) { 0 } else { 5_400_000 });
                        let title = ep
                            .as_ref()
                            .map(|e| format!("{} · {}", item.title, e.title))
                            .unwrap_or_else(|| item.title.clone());
                        let poster = ep
                            .as_ref()
                            .and_then(|e| e.poster_uri.clone())
                            .unwrap_or_else(|| item.poster_uri.clone());
                        (
                            Some(title),
                            Some(poster),
                            dur,
                            item.is_live != Some(true) && dur > 0,
                            ep.map(|e| e.id),
                        )
                    } else {
                        (None, None, 5_400_000, true, episode_id.clone())
                    };

                let start_pos = start_offset_ms.unwrap_or(0);
                if start_pos < 0 || (seekable && duration_ms > 0 && start_pos > duration_ms) {
                    return Err(PlayerControlError {
                        code: CommandErrorCode::OutOfWindow,
                        message: "requested startOffsetMs is outside content duration".to_owned(),
                    });
                }

                self.plane.set_fullscreen().map_err(plane_to_control_err)?;
                let base_cap = inner.system_quality_cap;
                inner.mpv.reset_session();
                inner
                    .mpv
                    .set_base_quality_cap(base_cap)
                    .map_err(mpv_to_control_err)?;
                inner.mpv.set_speed(1.0).map_err(mpv_to_control_err)?;
                inner.mpv.set_paused(false).map_err(mpv_to_control_err)?;

                inner.timeline = StreamTimeline::vod();
                inner.active_stream = None;
                inner.excluded_hosts.clear();

                let vod_drm = load_vod_stream(&mut inner, content_id, resolved_ep.as_deref(), (start_pos > 0).then_some(start_pos))?.unwrap_or(*source == ContentSource::Vod);

                inner.snapshot.mode = PlaybackMode::Vod;
                inner.snapshot.channel_id = None;
                inner.snapshot.content_id = Some(content_id.clone());
                inner.snapshot.program_id = None;
                inner.snapshot.episode_id = resolved_ep;
                inner.snapshot.title = title;
                inner.snapshot.poster_uri = poster_uri;
                inner.snapshot.source_app = Some(source.default_app());
                inner.snapshot.paused = false;
                inner.snapshot.speed = 1.0;
                inner.snapshot.position_ms = start_pos;
                inner.snapshot.buffered_ahead_ms = 15_000;
                inner.snapshot.window = TimelineWindow {
                    min_seek_ms: 0,
                    max_seek_ms: duration_ms,
                    seekable,
                };
                inner.snapshot.abr_cap = Some(inner.mpv.abr_cap());
                inner.snapshot.drm_protected = Some(vod_drm);
                inner.snapshot.ack_tx(*tx_id, now_ms);

                inner.coalescer.reset();
                inner.watchdog = WatchdogState::new(inner.last_mono_ms);
                if start_pos > 0 {
                    inner.watchdog.set_initial_seek_pending(true);
                }

                Ok(inner.snapshot.clone())
            }
            ClientCommand::SeekTo { tx_id, target_ms } => {
                let mono = inner.last_mono_ms;
                apply_seek_internal(&mut inner, *target_ms, now_ms, mono)?;
                inner.snapshot.ack_tx(*tx_id, now_ms);
                Ok(inner.snapshot.clone())
            }
            ClientCommand::SetPaused { tx_id, paused } => {
                if inner.snapshot.mode == PlaybackMode::Idle {
                    return Err(PlayerControlError {
                        code: CommandErrorCode::InvalidCommand,
                        message: "cannot pause or resume while player is idle".to_owned(),
                    });
                }
                inner.mpv.set_paused(*paused).map_err(mpv_to_control_err)?;
                inner.snapshot.paused = *paused;
                inner.snapshot.ack_tx(*tx_id, now_ms);
                Ok(inner.snapshot.clone())
            }
            ClientCommand::SetSpeed { tx_id, speed } => {
                if inner.snapshot.mode == PlaybackMode::Idle {
                    return Err(PlayerControlError {
                        code: CommandErrorCode::InvalidCommand,
                        message: "cannot set speed while player is idle".to_owned(),
                    });
                }
                let speed_val = speed.as_f64();
                if !inner.snapshot.window.seekable && (speed_val - 1.0).abs() > 1e-9 {
                    return Err(PlayerControlError {
                        code: CommandErrorCode::OutOfWindow,
                        message: "speed changes are unavailable for non-seekable streams".to_owned(),
                    });
                }
                inner
                    .mpv
                    .set_speed(speed_val)
                    .map_err(mpv_to_control_err)?;
                inner.snapshot.speed = inner.mpv.speed();
                inner.snapshot.abr_cap = Some(inner.mpv.abr_cap());
                inner.snapshot.ack_tx(*tx_id, now_ms);
                Ok(inner.snapshot.clone())
            }
            ClientCommand::StepProgram { tx_id, direction } => {
                if inner.snapshot.mode == PlaybackMode::Idle {
                    return Err(PlayerControlError {
                        code: CommandErrorCode::InvalidCommand,
                        message: "cannot step program while player is idle".to_owned(),
                    });
                }
                let ch_id = inner.snapshot.channel_id.clone().ok_or_else(|| PlayerControlError {
                    code: CommandErrorCode::InvalidCommand,
                    message: "step program requires active TV channel".to_owned(),
                })?;

                let live_edge_ms =
                    compute_live_edge_ms(&inner.snapshot, inner.snapshot.server_time_ms, now_ms)
                        .max(now_ms);
                let min_seek_ms = inner.snapshot.window.min_seek_ms;
                let window = find_programs_at_position(
                    &inner.epg_programs,
                    Some(&ch_id),
                    inner.snapshot.position_ms,
                );

                match direction {
                    StepDirection::Prev => {
                        if let Some(prev) = window.previous_program
                            && inner.snapshot.window.seekable
                            && prev.can_archive != Some(false)
                            && prev.start_ms >= min_seek_ms
                        {
                            inner.mpv.set_speed(1.0).map_err(mpv_to_control_err)?;
                            inner.timeline = StreamTimeline::archive(prev.start_ms, Some(prev.start_ms), Some(prev.end_ms));
                            if inner.resolver.is_some() { load_channel_stream(&mut inner, &ch_id, Some(&prev.id), Some(0))?; } else { inner.mpv.seek_ms(0).map_err(mpv_to_control_err)?; }
                            inner.snapshot.mode = PlaybackMode::Archive;
                            inner.snapshot.speed = 1.0;
                            inner.snapshot.abr_cap = Some(inner.mpv.abr_cap());
                            inner.snapshot.position_ms = prev.start_ms;
                            inner.snapshot.program_id = Some(prev.id);
                            inner.snapshot.title = Some(prev.title);
                            inner.snapshot.poster_uri = prev.poster_uri;
                            inner.snapshot.window.max_seek_ms = live_edge_ms;
                            let mono = inner.last_mono_ms;
                            inner.watchdog.notify_seek(0, mono);
                            inner.snapshot.ack_tx(*tx_id, now_ms);
                            return Ok(inner.snapshot.clone());
                        }
                        Err(PlayerControlError {
                            code: CommandErrorCode::OutOfWindow,
                            message: "no archived previous program in DVR window".to_owned(),
                        })
                    }
                    StepDirection::Next => {
                        if inner.snapshot.mode == PlaybackMode::Archive {
                            if let Some(next) = window.next_program {
                                if next.start_ms < live_edge_ms - LIVE_EDGE_SNAP_THRESHOLD_MS {
                                    inner.mpv.set_speed(1.0).map_err(mpv_to_control_err)?;
                                    inner.timeline = StreamTimeline::archive(next.start_ms, Some(next.start_ms), Some(next.end_ms));
                                    if inner.resolver.is_some() { load_channel_stream(&mut inner, &ch_id, Some(&next.id), Some(0))?; } else { inner.mpv.seek_ms(0).map_err(mpv_to_control_err)?; }
                                    inner.snapshot.mode = PlaybackMode::Archive;
                                    inner.snapshot.speed = 1.0;
                                    inner.snapshot.abr_cap = Some(inner.mpv.abr_cap());
                                    inner.snapshot.position_ms = next.start_ms;
                                    inner.snapshot.program_id = Some(next.id);
                                    inner.snapshot.title = Some(next.title);
                                    inner.snapshot.poster_uri = next.poster_uri;
                                    inner.snapshot.window.max_seek_ms = live_edge_ms;
                                    let mono = inner.last_mono_ms;
                                    inner.watchdog.notify_seek(0, mono);
                                    inner.snapshot.ack_tx(*tx_id, now_ms);
                                    return Ok(inner.snapshot.clone());
                                }
                                inner.mpv.set_speed(1.0).map_err(mpv_to_control_err)?;
                                inner.timeline = StreamTimeline::live(live_edge_ms);
                                inner.mpv.clear_seek_position();
                                let _ = load_channel_stream(&mut inner, &ch_id, None, None);
                                inner.snapshot.mode = PlaybackMode::Live;
                                inner.snapshot.speed = 1.0;
                                inner.snapshot.abr_cap = Some(inner.mpv.abr_cap());
                                inner.snapshot.position_ms = live_edge_ms;
                                inner.snapshot.program_id = Some(next.id);
                                inner.snapshot.title = Some(next.title);
                                inner.snapshot.poster_uri = next.poster_uri;
                                inner.snapshot.window.max_seek_ms = live_edge_ms;
                                inner.snapshot.ack_tx(*tx_id, now_ms);
                                return Ok(inner.snapshot.clone());
                            }
                            inner.mpv.set_speed(1.0).map_err(mpv_to_control_err)?;
                            inner.mpv.clear_seek_position();
                            inner.snapshot.mode = PlaybackMode::Live;
                            inner.snapshot.speed = 1.0;
                            inner.snapshot.abr_cap = Some(inner.mpv.abr_cap());
                            inner.snapshot.position_ms = live_edge_ms;
                            inner.snapshot.window.max_seek_ms = live_edge_ms;
                            inner.snapshot.ack_tx(*tx_id, now_ms);
                            return Ok(inner.snapshot.clone());
                        }
                        Err(PlayerControlError {
                            code: CommandErrorCode::OutOfWindow,
                            message: "already at live broadcast edge".to_owned(),
                        })
                    }
                }
            }
            ClientCommand::StopPlayback { tx_id } => {
                self.plane.hide().map_err(plane_to_control_err)?;
                inner.mpv.reset_session();
                inner.mpv.set_speed(1.0).map_err(mpv_to_control_err)?;

                inner.snapshot.mode = PlaybackMode::Idle;
                inner.snapshot.channel_id = None;
                inner.snapshot.content_id = None;
                inner.snapshot.program_id = None;
                inner.snapshot.episode_id = None;
                inner.snapshot.title = None;
                inner.snapshot.poster_uri = None;
                inner.snapshot.paused = false;
                inner.snapshot.speed = 1.0;
                inner.snapshot.position_ms = 0;
                inner.snapshot.buffered_ahead_ms = 0;
                inner.snapshot.window = TimelineWindow::default();
                inner.snapshot.abr_cap = Some(inner.system_quality_cap);
                inner.snapshot.drm_protected = Some(false);
                inner.snapshot.ack_tx(*tx_id, now_ms);

                inner.coalescer.reset();
                inner.watchdog = WatchdogState::new(inner.last_mono_ms);
                inner.active_stream = None;
                inner.timeline = StreamTimeline::vod();

                Ok(inner.snapshot.clone())
            }
            ClientCommand::SetVolume {
                tx_id,
                volume,
                delta,
                muted,
            } => {
                let cur = f64::from(inner.snapshot.volume.unwrap_or(100));
                let next_vol = if let Some(v) = volume {
                    if !v.is_finite() {
                        return Err(PlayerControlError {
                            code: CommandErrorCode::InvalidCommand,
                            message: "volume must be finite".to_owned(),
                        });
                    }
                    v.round().clamp(0.0, 100.0) as u8
                } else if let Some(d) = delta {
                    if !d.is_finite() {
                        return Err(PlayerControlError {
                            code: CommandErrorCode::InvalidCommand,
                            message: "volume delta must be finite".to_owned(),
                        });
                    }
                    (cur + d).round().clamp(0.0, 100.0) as u8
                } else {
                    inner.snapshot.volume.unwrap_or(100)
                };

                inner
                    .mpv
                    .set_volume(next_vol)
                    .map_err(mpv_to_control_err)?;
                inner.snapshot.volume = Some(next_vol);
                if let Some(m) = muted {
                    inner.mpv.set_muted(*m).map_err(mpv_to_control_err)?;
                    inner.snapshot.muted = Some(*m);
                }
                inner.snapshot.ack_tx(*tx_id, now_ms);
                Ok(inner.snapshot.clone())
            }
            ClientCommand::SetSystemPref {
                tx_id, quality_cap, ..
            } => {
                if let Some(cap) = quality_cap {
                    inner.system_quality_cap = *cap;
                    inner
                        .mpv
                        .set_base_quality_cap(*cap)
                        .map_err(mpv_to_control_err)?;
                    inner.snapshot.abr_cap = Some(inner.mpv.abr_cap());
                }
                inner.snapshot.ack_tx(*tx_id, now_ms);
                Ok(inner.snapshot.clone())
            }
            _ => Err(PlayerControlError {
                code: CommandErrorCode::InvalidCommand,
                message: "command is not handled by player controller".to_owned(),
            }),
        }
    }
}

fn apply_seek_internal(
    inner: &mut ControllerInner,
    target_ms: i64,
    wall_now_ms: i64,
    mono_now_ms: i64,
) -> Result<(), PlayerControlError> {
    if inner.snapshot.mode == PlaybackMode::Idle {
        return Err(PlayerControlError {
            code: CommandErrorCode::OutOfWindow,
            message: "cannot seek while player is idle".to_owned(),
        });
    }
    if !inner.snapshot.window.seekable {
        return Err(PlayerControlError {
            code: CommandErrorCode::OutOfWindow,
            message: "current stream does not support seeking".to_owned(),
        });
    }

    if inner.snapshot.mode == PlaybackMode::Vod {
        let max_ms = inner.snapshot.window.max_seek_ms;
        if target_ms < 0 || (max_ms > 0 && target_ms > max_ms) {
            return Err(PlayerControlError {
                code: CommandErrorCode::OutOfWindow,
                message: "seek target is outside VOD duration".to_owned(),
            });
        }
        seek_stream_ms(inner, target_ms)?;
        inner.snapshot.position_ms = target_ms;
        inner.watchdog.notify_seek(target_ms, mono_now_ms);
        return Ok(());
    }

    let live_edge_ms =
        compute_live_edge_ms(&inner.snapshot, inner.snapshot.server_time_ms, wall_now_ms)
            .max(wall_now_ms);
    let min_seek_ms = inner.snapshot.window.min_seek_ms;
    if target_ms < min_seek_ms || target_ms > live_edge_ms {
        return Err(PlayerControlError {
            code: CommandErrorCode::OutOfWindow,
            message: "seek target is outside DVR archive window".to_owned(),
        });
    }

    let prog = find_programs_at_position(&inner.epg_programs, inner.snapshot.channel_id.as_deref(), target_ms).current_program;
    let plan = plan_seek(inner.snapshot.mode, inner.snapshot.program_id.as_deref(), &inner.timeline, target_ms, live_edge_ms, prog.as_ref());
    let (next_mode, next_pos, mut next_speed, mut next_abr, seek_watchdog_ms) = match plan {
        SeekPlan::SwitchToLive { live_edge_ms } => (PlaybackMode::Live, live_edge_ms, 1.0, inner.system_quality_cap, 0),
        SeekPlan::InStream { target_wall_ms, stream_offset_ms } => {
            seek_stream_ms(inner, stream_offset_ms)?;
            (PlaybackMode::Archive, target_wall_ms, inner.snapshot.speed, inner.snapshot.abr_cap.unwrap_or(inner.system_quality_cap), stream_offset_ms)
        }
        SeekPlan::OpenArchiveSlot { program_id, slot_start_ms, slot_end_ms, target_wall_ms, stream_offset_ms } => {
            inner.timeline = StreamTimeline::archive(slot_start_ms, program_id.as_ref().map(|_| slot_start_ms), slot_end_ms);
            if let Some(ch_id) = inner.snapshot.channel_id.clone() && inner.resolver.is_some() {
                load_channel_stream(inner, &ch_id, program_id.as_deref(), Some(stream_offset_ms))?;
            } else {
                seek_stream_ms(inner, stream_offset_ms)?;
            }
            (PlaybackMode::Archive, target_wall_ms, inner.snapshot.speed, inner.snapshot.abr_cap.unwrap_or(inner.system_quality_cap), stream_offset_ms)
        }
    };
    if (next_speed - inner.snapshot.speed).abs() > 1e-9 {
        inner.mpv.set_speed(next_speed).map_err(mpv_to_control_err)?;
        next_abr = inner.mpv.abr_cap();
        next_speed = inner.mpv.speed();
    }
    if next_mode == PlaybackMode::Live {
        let was_archive = inner.snapshot.mode == PlaybackMode::Archive;
        inner.timeline = StreamTimeline::live(live_edge_ms);
        inner.mpv.clear_seek_position();
        if was_archive && let Some(ch_id) = inner.snapshot.channel_id.clone() && inner.resolver.is_some() {
            load_channel_stream(inner, &ch_id, None, None)?;
        }
    }
    inner.snapshot.mode = next_mode;
    inner.snapshot.speed = next_speed;
    inner.snapshot.abr_cap = Some(next_abr);
    inner.snapshot.position_ms = next_pos;
    inner.snapshot.window.max_seek_ms = live_edge_ms;
    if let Some(p) = prog {
        inner.snapshot.program_id = Some(p.id);
        inner.snapshot.title = Some(p.title);
        if p.poster_uri.is_some() { inner.snapshot.poster_uri = p.poster_uri; }
    }
    inner.watchdog.notify_seek(seek_watchdog_ms, mono_now_ms);
    Ok(())
}

fn seek_stream_ms(inner: &mut ControllerInner, stream_offset_ms: i64) -> Result<(), PlayerControlError> {
    let clamped = stream_offset_ms.max(0);
    match inner.mpv.seek_ms(clamped) {
        Ok(()) => Ok(()),
        Err(MpvError::MpvCode { code: -12, .. }) if !inner.watchdog.is_av_started() => {
            inner.mpv.set_property_string("start", &format!("+{:.3}", clamped as f64 / 1000.0)).map_err(mpv_to_control_err)
        }
        Err(err) => Err(mpv_to_control_err(err)),
    }
}

fn record_failed_host_inner(inner: &mut ControllerInner, host: &str) {
    if !host.is_empty() && !inner.excluded_hosts.iter().any(|h| h == host) { inner.excluded_hosts.push(host.to_owned()); }
}

fn handle_mpv_event(inner: &mut ControllerInner, ev: MpvEventKind, mono_now_ms: i64, mpv_eof: &mut bool, mpv_error: &mut bool) {
    match ev {
        MpvEventKind::FileLoaded | MpvEventKind::PlaybackRestart => {
            inner.watchdog.notify_av_started(mono_now_ms);
            inner.watchdog.notify_initial_seek_done();
        }
        MpvEventKind::EndFile { reason, error } => {
            if reason == MPV_END_FILE_REASON_ERROR || error < 0 { *mpv_error = true; } else if reason == MPV_END_FILE_REASON_EOF { *mpv_eof = true; }
        }
        _ => {}
    }
}

fn apply_resolved_stream(inner: &mut ControllerInner, resolved: ResolvedStream, start_stream_ms: Option<i64>) -> Result<bool, PlayerControlError> {
    let hdr_refs: Vec<(&str, &str)> = inner.stream_headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    inner.mpv.load_url(&resolved.stream_url, &hdr_refs, start_stream_ms).map_err(mpv_to_control_err)?;
    let drm = resolved.drm_widevine;
    inner.active_stream = Some(resolved);
    Ok(drm)
}

fn load_channel_stream(inner: &mut ControllerInner, channel_id: &str, program_id: Option<&str>, start_stream_ms: Option<i64>) -> Result<Option<bool>, PlayerControlError> {
    let Some(resolver) = inner.resolver.clone() else { return Ok(None); };
    let resolved = resolver.resolve_channel_stream(channel_id, program_id, &inner.excluded_hosts)?;
    Ok(Some(apply_resolved_stream(inner, resolved, start_stream_ms)?))
}

fn load_vod_stream(inner: &mut ControllerInner, content_id: &str, episode_id: Option<&str>, start_stream_ms: Option<i64>) -> Result<Option<bool>, PlayerControlError> {
    let Some(resolver) = inner.resolver.clone() else { return Ok(None); };
    let resolved = resolver.resolve_vod_stream(content_id, episode_id, inner.mpv.abr_cap(), &inner.excluded_hosts)?;
    Ok(Some(apply_resolved_stream(inner, resolved, start_stream_ms)?))
}

fn perform_mirror_failover(inner: &mut ControllerInner) -> Option<String> {
    if let Some(host) = inner.active_stream.as_ref().map(|s| s.host.clone()) { record_failed_host_inner(inner, &host); }
    let resume_ms = match inner.snapshot.mode {
        PlaybackMode::Vod => Some(inner.snapshot.position_ms.max(0)),
        PlaybackMode::Archive => Some(inner.timeline.wall_to_stream_ms(inner.snapshot.position_ms)),
        _ => None,
    };
    if let Some(mirror) = inner.active_stream.as_ref().and_then(|s| pick_next_mirror(&s.candidates, &inner.excluded_hosts)) {
        let hdr_refs: Vec<(&str, &str)> = inner.stream_headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        if inner.mpv.load_url(&mirror.url, &hdr_refs, resume_ms).is_ok() {
            if let Some(active) = inner.active_stream.as_mut() { active.host = mirror.host; active.stream_url = mirror.url.clone(); }
            return Some(mirror.url);
        }
    }
    let loaded = match inner.snapshot.mode {
        PlaybackMode::Live | PlaybackMode::Archive => {
            let ch_id = inner.snapshot.channel_id.clone()?;
            let prog = (inner.snapshot.mode == PlaybackMode::Archive).then(|| inner.snapshot.program_id.clone()).flatten();
            load_channel_stream(inner, &ch_id, prog.as_deref(), resume_ms).is_ok()
        }
        PlaybackMode::Vod => {
            let cid = inner.snapshot.content_id.clone()?;
            let ep = inner.snapshot.episode_id.clone();
            load_vod_stream(inner, &cid, ep.as_deref(), resume_ms).is_ok()
        }
        PlaybackMode::Idle => false,
    };
    loaded.then(|| inner.active_stream.as_ref().map(|s| s.stream_url.clone())).flatten()
}

fn mpv_to_control_err(err: MpvError) -> PlayerControlError {
    PlayerControlError {
        code: CommandErrorCode::StreamUnavailable,
        message: err.to_string(),
    }
}

fn plane_to_control_err(err: crate::plane::PlaneError) -> PlayerControlError {
    PlayerControlError {
        code: CommandErrorCode::StreamUnavailable,
        message: err.to_string(),
    }
}

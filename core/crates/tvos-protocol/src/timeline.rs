use crate::types::{
    AbrCap, ClientCommand, ContentSource, EpgProgram, PlaybackMode, PlayerSnapshot, SourceApp,
    TimelineWindow,
};

pub const LIVE_EDGE_SNAP_THRESHOLD_MS: i64 = 1500;
pub const LIVE_ARCHIVE_HYSTERESIS_MS: i64 = 3000;

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTimelineState {
    pub position_ms: i64,
    pub live_edge_ms: i64,
    pub effective_mode: PlaybackMode,
    pub effective_speed: f64,
    pub current_program: Option<EpgProgram>,
    pub previous_program: Option<EpgProgram>,
    pub next_program: Option<EpgProgram>,
    pub progress_fraction: f64,
    pub lag_from_live_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProgramWindow {
    pub current_program: Option<EpgProgram>,
    pub previous_program: Option<EpgProgram>,
    pub next_program: Option<EpgProgram>,
}

fn clamp_i64(value: f64, min: i64, max: i64) -> i64 {
    if max <= min {
        return min;
    }
    if !value.is_finite() {
        return min;
    }
    let rounded = value.round();
    if rounded <= min as f64 {
        min
    } else if rounded >= max as f64 {
        max
    } else {
        rounded as i64
    }
}

fn clamp01(value: f64) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        0.0
    } else if value >= 1.0 {
        1.0
    } else {
        value
    }
}

pub fn compute_live_edge_ms(snapshot: &PlayerSnapshot, received_at_ms: i64, now_ms: i64) -> i64 {
    match snapshot.mode {
        PlaybackMode::Idle => 0,
        PlaybackMode::Vod => snapshot.window.max_seek_ms.max(0),
        PlaybackMode::Live | PlaybackMode::Archive => {
            let elapsed = if snapshot.paused {
                0
            } else {
                (now_ms - received_at_ms).max(0)
            };
            snapshot.window.max_seek_ms + elapsed
        }
    }
}

pub fn compute_interpolated_position_ms(
    snapshot: &PlayerSnapshot,
    received_at_ms: i64,
    now_ms: i64,
) -> i64 {
    if snapshot.mode == PlaybackMode::Idle {
        return 0;
    }
    let elapsed = (now_ms - received_at_ms).max(0) as f64;
    let raw = if snapshot.paused {
        snapshot.position_ms as f64
    } else {
        snapshot.position_ms as f64 + elapsed * snapshot.speed
    };

    if snapshot.mode == PlaybackMode::Vod {
        return clamp_i64(raw, 0, snapshot.window.max_seek_ms.max(0));
    }

    let live_edge_ms = compute_live_edge_ms(snapshot, received_at_ms, now_ms);
    let min_seek_ms = snapshot.window.min_seek_ms.min(live_edge_ms);
    clamp_i64(raw, min_seek_ms, live_edge_ms)
}

pub fn find_programs_at_position(
    programs: &[EpgProgram],
    channel_id: Option<&str>,
    position_ms: i64,
) -> ProgramWindow {
    let Some(channel_id) = channel_id else {
        return ProgramWindow::default();
    };
    if programs.is_empty() {
        return ProgramWindow::default();
    }

    let mut sorted: Vec<&EpgProgram> = programs
        .iter()
        .filter(|p| p.channel_id == channel_id)
        .collect();
    if sorted.is_empty() {
        return ProgramWindow::default();
    }

    sorted.sort_by_key(|p| (p.start_ms, p.end_ms));

    if let Some(current_idx) = sorted
        .iter()
        .position(|p| p.start_ms <= position_ms && position_ms < p.end_ms)
    {
        return ProgramWindow {
            current_program: Some(sorted[current_idx].clone()),
            previous_program: if current_idx > 0 {
                Some(sorted[current_idx - 1].clone())
            } else {
                None
            },
            next_program: sorted.get(current_idx + 1).map(|p| (*p).clone()),
        };
    }

    let mut previous_program = None;
    let mut next_program = None;
    for program in sorted {
        if program.end_ms <= position_ms {
            previous_program = Some(program.clone());
        } else if program.start_ms > position_ms && next_program.is_none() {
            next_program = Some(program.clone());
        }
    }

    ProgramWindow {
        current_program: None,
        previous_program,
        next_program,
    }
}

pub fn resolve_timeline_state(
    snapshot: &PlayerSnapshot,
    received_at_ms: i64,
    now_ms: i64,
    programs: &[EpgProgram],
) -> ResolvedTimelineState {
    let live_edge_ms = compute_live_edge_ms(snapshot, received_at_ms, now_ms);
    let position_ms = compute_interpolated_position_ms(snapshot, received_at_ms, now_ms);

    let mut effective_mode = snapshot.mode;
    let mut effective_speed = snapshot.speed;

    if snapshot.mode == PlaybackMode::Archive
        && !snapshot.paused
        && snapshot.speed >= 1.0
        && live_edge_ms - position_ms <= LIVE_EDGE_SNAP_THRESHOLD_MS
    {
        effective_mode = PlaybackMode::Live;
        effective_speed = 1.0;
    }

    let lag_from_live_ms = match effective_mode {
        PlaybackMode::Live | PlaybackMode::Archive => (live_edge_ms - position_ms).max(0),
        PlaybackMode::Idle | PlaybackMode::Vod => 0,
    };

    let ProgramWindow {
        current_program,
        previous_program,
        next_program,
    } = find_programs_at_position(programs, snapshot.channel_id.as_deref(), position_ms);

    let progress_fraction = match effective_mode {
        PlaybackMode::Idle => 0.0,
        PlaybackMode::Vod => {
            if snapshot.window.max_seek_ms > 0 {
                clamp01(position_ms as f64 / snapshot.window.max_seek_ms as f64)
            } else {
                0.0
            }
        }
        PlaybackMode::Live | PlaybackMode::Archive => {
            if let Some(ref curr) = current_program {
                if curr.end_ms > curr.start_ms {
                    clamp01(
                        (position_ms - curr.start_ms) as f64 / (curr.end_ms - curr.start_ms) as f64,
                    )
                } else {
                    1.0
                }
            } else if live_edge_ms > snapshot.window.min_seek_ms {
                clamp01(
                    (position_ms - snapshot.window.min_seek_ms) as f64
                        / (live_edge_ms - snapshot.window.min_seek_ms) as f64,
                )
            } else {
                1.0
            }
        }
    };

    ResolvedTimelineState {
        position_ms,
        live_edge_ms,
        effective_mode,
        effective_speed,
        current_program,
        previous_program,
        next_program,
        progress_fraction,
        lag_from_live_ms,
    }
}

pub fn format_duration_ms(ms: i64) -> String {
    let sign = if ms < 0 { "-" } else { "" };
    let total_seconds = (ms.unsigned_abs()) / 1000;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;

    if hours > 0 {
        format!("{sign}{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{sign}{minutes}:{seconds:02}")
    }
}

pub fn apply_optimistic_command_to_snapshot(
    snapshot: &PlayerSnapshot,
    command: &ClientCommand,
    base_received_at_ms: i64,
    command_time_ms: i64,
) -> PlayerSnapshot {
    let current_pos =
        compute_interpolated_position_ms(snapshot, base_received_at_ms, command_time_ms);
    let live_edge = compute_live_edge_ms(snapshot, base_received_at_ms, command_time_ms);

    match command {
        ClientCommand::SeekTo { target_ms, .. } => {
            if snapshot.mode == PlaybackMode::Idle {
                return snapshot.clone();
            }
            if snapshot.mode == PlaybackMode::Vod {
                let clamped = clamp_i64(*target_ms as f64, 0, snapshot.window.max_seek_ms.max(0));
                let mut next = snapshot.clone();
                next.server_time_ms = command_time_ms;
                next.position_ms = clamped;
                return next;
            }
            let min_seek = snapshot.window.min_seek_ms.min(live_edge);
            let clamped = clamp_i64(*target_ms as f64, min_seek, live_edge);
            let is_at_live_edge = live_edge - clamped <= LIVE_EDGE_SNAP_THRESHOLD_MS;
            let mut next = snapshot.clone();
            next.server_time_ms = command_time_ms;
            next.mode = if is_at_live_edge {
                PlaybackMode::Live
            } else {
                PlaybackMode::Archive
            };
            next.speed = if is_at_live_edge { 1.0 } else { snapshot.speed };
            next.position_ms = clamped;
            next.window = TimelineWindow {
                max_seek_ms: live_edge,
                ..snapshot.window
            };
            next
        }
        ClientCommand::SetPaused { paused, .. } => {
            let mut next = snapshot.clone();
            next.server_time_ms = command_time_ms;
            next.paused = *paused;
            next.position_ms = current_pos;
            if matches!(snapshot.mode, PlaybackMode::Live | PlaybackMode::Archive) {
                next.window = TimelineWindow {
                    max_seek_ms: live_edge,
                    ..snapshot.window
                };
            }
            next
        }
        ClientCommand::SetSpeed { speed, .. } => {
            let mut next = snapshot.clone();
            let speed_val = speed.as_f64();
            next.server_time_ms = command_time_ms;
            next.speed = speed_val;
            next.position_ms = current_pos;
            if speed_val > 1.25 {
                next.abr_cap = Some(AbrCap::P720);
            }
            if matches!(snapshot.mode, PlaybackMode::Live | PlaybackMode::Archive) {
                next.window = TimelineWindow {
                    max_seek_ms: live_edge,
                    ..snapshot.window
                };
            }
            next
        }
        ClientCommand::PlayChannel {
            channel_id,
            start_timestamp_ms,
            ..
        } => {
            let is_archive = start_timestamp_ms.is_some();
            let target_pos = start_timestamp_ms.unwrap_or(command_time_ms);
            let mut next = snapshot.clone();
            next.server_time_ms = command_time_ms;
            next.mode = if is_archive {
                PlaybackMode::Archive
            } else {
                PlaybackMode::Live
            };
            next.channel_id = Some(channel_id.clone());
            next.content_id = None;
            next.episode_id = None;
            next.source_app = Some(SourceApp::Sweettv);
            next.paused = false;
            next.speed = 1.0;
            next.position_ms = target_pos;
            next
        }
        ClientCommand::PlayContent {
            source,
            content_id,
            episode_id,
            start_offset_ms,
            ..
        } => {
            let mut next = snapshot.clone();
            next.server_time_ms = command_time_ms;
            next.mode = PlaybackMode::Vod;
            next.channel_id = None;
            next.content_id = Some(content_id.clone());
            next.episode_id = episode_id.clone();
            next.source_app = Some(match source {
                ContentSource::Youtube => SourceApp::Youtube,
                ContentSource::Vod => SourceApp::Sweettv,
            });
            next.paused = false;
            next.speed = 1.0;
            next.position_ms = start_offset_ms.unwrap_or(0).max(0);
            next
        }
        ClientCommand::StopPlayback { .. } => {
            let mut next = snapshot.clone();
            next.server_time_ms = command_time_ms;
            next.mode = PlaybackMode::Idle;
            next.channel_id = None;
            next.content_id = None;
            next.program_id = None;
            next.episode_id = None;
            next.paused = false;
            next.speed = 1.0;
            next.position_ms = 0;
            next.buffered_ahead_ms = 0;
            next
        }
        ClientCommand::SetVolume {
            volume,
            delta,
            muted,
            ..
        } => {
            let current_vol = snapshot.volume.unwrap_or(100) as f64;
            let next_vol = if let Some(v) = volume {
                clamp_i64(*v, 0, 100) as u8
            } else if let Some(d) = delta {
                clamp_i64(current_vol + *d, 0, 100) as u8
            } else {
                snapshot.volume.unwrap_or(100)
            };
            let mut next = snapshot.clone();
            next.volume = Some(next_vol);
            if let Some(m) = muted {
                next.muted = Some(*m);
            }
            next
        }
        _ => snapshot.clone(),
    }
}

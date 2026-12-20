use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;
use tvos_protocol::{
    AbrCap, CommandErrorCode, EpgProgram, LIVE_ARCHIVE_HYSTERESIS_MS,
    LIVE_EDGE_SNAP_THRESHOLD_MS, PlaybackMode, PlayerControlError,
};
use url::Url;

pub const COALESCE_WINDOW_MS: i64 = 600;
pub const TV_RIGHT_STEPS_SEC: &[i64] = &[60, 180, 300];
pub const TV_LEFT_STEPS_SEC: &[i64] = &[-15, -60];
pub const VOD_RIGHT_STEPS_SEC: &[i64] = &[30];
pub const VOD_LEFT_STEPS_SEC: &[i64] = &[-10];

pub const STARTUP_GRACE_MS: i64 = 30_000;
pub const SEEK_GRACE_MS: i64 = 15_000;
pub const STALL_TIMEOUT_MS: i64 = 8_000;
pub const FAILOVER_COOLDOWN_MS: i64 = 6_000;
pub const HEALTHY_RESET_MS: i64 = 30_000;
pub const MAX_FAILOVERS: u32 = 3;
pub const SLOT_END_MARGIN_MS: i64 = 45_000;
pub const POSITION_ADVANCE_THRESHOLD_MS: i64 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekDirection {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeekCoalescer {
    window_ms: i64,
    total_sec: i64,
    last_dir: Option<SeekDirection>,
    dir_count: usize,
    last_ts_ms: Option<i64>,
    pending: bool,
}

impl Default for SeekCoalescer {
    fn default() -> Self {
        Self::new(COALESCE_WINDOW_MS)
    }
}

impl SeekCoalescer {
    pub fn new(window_ms: i64) -> Self {
        Self {
            window_ms: window_ms.max(0),
            total_sec: 0,
            last_dir: None,
            dir_count: 0,
            last_ts_ms: None,
            pending: false,
        }
    }

    pub const fn window_ms(&self) -> i64 {
        self.window_ms
    }

    pub const fn has_pending(&self) -> bool {
        self.pending
    }

    pub const fn pending_seconds(&self) -> i64 {
        self.total_sec
    }

    pub fn reset(&mut self) {
        self.total_sec = 0;
        self.last_dir = None;
        self.dir_count = 0;
        self.last_ts_ms = None;
        self.pending = false;
    }

    pub fn push(&mut self, direction: SeekDirection, now_mono_ms: i64, is_vod: bool) -> i64 {
        let steps = match (is_vod, direction) {
            (true, SeekDirection::Right) => VOD_RIGHT_STEPS_SEC,
            (true, SeekDirection::Left) => VOD_LEFT_STEPS_SEC,
            (false, SeekDirection::Right) => TV_RIGHT_STEPS_SEC,
            (false, SeekDirection::Left) => TV_LEFT_STEPS_SEC,
        };

        let idx = if self.last_dir == Some(direction) {
            let cur = self.dir_count;
            self.dir_count += 1;
            cur
        } else {
            self.last_dir = Some(direction);
            self.dir_count = 1;
            0
        };

        let step = steps[idx.min(steps.len() - 1)];
        self.total_sec += step;
        self.last_ts_ms = Some(now_mono_ms);
        self.pending = true;
        self.total_sec
    }

    pub fn push_seconds(&mut self, seconds: i64, now_mono_ms: i64) -> i64 {
        self.total_sec += seconds;
        self.last_dir = None;
        self.dir_count = 0;
        self.last_ts_ms = Some(now_mono_ms);
        self.pending = true;
        self.total_sec
    }

    pub fn flush(&mut self, now_mono_ms: i64, force: bool) -> Option<i64> {
        let last_ts = self.last_ts_ms?;
        if !self.pending {
            return None;
        }
        if !force && (now_mono_ms - last_ts) < self.window_ms {
            return None;
        }
        let delta = self.total_sec;
        self.reset();
        Some(delta)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogAction {
    Ok,
    Cooldown,
    Failover,
    GiveUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchdogDecision {
    pub action: WatchdogAction,
    pub resume_pos_ms: i64,
    pub failover_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchdogState {
    session_start_mono_ms: i64,
    av_started: bool,
    initial_seek_done: bool,
    seek_grace_until_ms: i64,
    initialized: bool,
    last_pos_ms: i64,
    last_advance_mono_ms: i64,
    healthy_since_mono_ms: Option<i64>,
    last_failover_mono_ms: Option<i64>,
    failover_count: u32,
    was_paused: bool,
    last_good_pos_ms: i64,
}

impl WatchdogState {
    pub fn new(session_start_mono_ms: i64) -> Self {
        Self {
            session_start_mono_ms,
            av_started: false,
            initial_seek_done: true,
            seek_grace_until_ms: 0,
            initialized: false,
            last_pos_ms: 0,
            last_advance_mono_ms: session_start_mono_ms,
            healthy_since_mono_ms: None,
            last_failover_mono_ms: None,
            failover_count: 0,
            was_paused: false,
            last_good_pos_ms: 0,
        }
    }

    pub fn set_initial_seek_pending(&mut self, pending: bool) {
        self.initial_seek_done = !pending;
    }

    pub fn notify_initial_seek_done(&mut self) {
        self.initial_seek_done = true;
    }

    pub fn notify_av_started(&mut self, now_mono_ms: i64) {
        self.av_started = true;
        if self.initialized {
            self.last_advance_mono_ms = self.last_advance_mono_ms.max(now_mono_ms);
        } else {
            self.last_advance_mono_ms = now_mono_ms;
        }
    }

    pub fn notify_seek(&mut self, target_pos_ms: i64, now_mono_ms: i64) {
        self.seek_grace_until_ms = now_mono_ms + SEEK_GRACE_MS;
        self.last_pos_ms = target_pos_ms;
        self.last_good_pos_ms = target_pos_ms.max(0);
        self.last_advance_mono_ms = self.seek_grace_until_ms;
    }

    pub const fn failover_count(&self) -> u32 {
        self.failover_count
    }

    pub const fn is_av_started(&self) -> bool {
        self.av_started
    }

    pub const fn seek_grace_until_ms(&self) -> i64 {
        self.seek_grace_until_ms
    }

    pub fn evaluate(
        &mut self,
        pos_ms: i64,
        now_mono_ms: i64,
        paused: bool,
        ended: bool,
        expected_duration_ms: i64,
    ) -> WatchdogDecision {
        if !self.initialized {
            let init_pos = pos_ms.max(0);
            self.initialized = true;
            self.last_pos_ms = pos_ms;
            self.last_advance_mono_ms = now_mono_ms;
            self.healthy_since_mono_ms = if paused { None } else { Some(now_mono_ms) };
            self.was_paused = paused;
            self.last_good_pos_ms = init_pos;
            if !ended {
                return WatchdogDecision {
                    action: WatchdogAction::Ok,
                    resume_pos_ms: init_pos,
                    failover_count: self.failover_count,
                };
            }
        }

        let advanced = (pos_ms - self.last_pos_ms).abs() >= POSITION_ADVANCE_THRESHOLD_MS;
        if advanced {
            self.last_pos_ms = pos_ms;
            self.last_good_pos_ms = pos_ms.max(0);
            self.last_advance_mono_ms = now_mono_ms;
            if !paused {
                match self.healthy_since_mono_ms {
                    None => self.healthy_since_mono_ms = Some(now_mono_ms),
                    Some(since)
                        if self.failover_count > 0 && (now_mono_ms - since) >= HEALTHY_RESET_MS =>
                    {
                        self.failover_count = 0;
                    }
                    _ => {}
                }
            }
        }

        if paused && !ended {
            self.healthy_since_mono_ms = None;
            self.was_paused = true;
            self.last_advance_mono_ms = now_mono_ms;
            return WatchdogDecision {
                action: WatchdogAction::Ok,
                resume_pos_ms: self.last_good_pos_ms,
                failover_count: self.failover_count,
            };
        }

        if self.was_paused && !paused {
            self.was_paused = false;
            self.last_advance_mono_ms = now_mono_ms;
            self.healthy_since_mono_ms = Some(now_mono_ms);
        }

        let in_startup_grace = !(self.av_started && self.initial_seek_done)
            && (now_mono_ms - self.session_start_mono_ms < STARTUP_GRACE_MS);
        let in_seek_grace = now_mono_ms < self.seek_grace_until_ms;

        if !ended && (in_startup_grace || in_seek_grace) {
            return WatchdogDecision {
                action: WatchdogAction::Ok,
                resume_pos_ms: self.last_good_pos_ms,
                failover_count: self.failover_count,
            };
        }

        let truncated_eof = ended
            && (expected_duration_ms <= 0 || pos_ms < expected_duration_ms - SLOT_END_MARGIN_MS);
        let stalled =
            !ended && !paused && (now_mono_ms - self.last_advance_mono_ms >= STALL_TIMEOUT_MS);

        if truncated_eof || stalled {
            if let Some(last_fo) = self.last_failover_mono_ms
                && (now_mono_ms - last_fo) < FAILOVER_COOLDOWN_MS
            {
                return WatchdogDecision {
                    action: WatchdogAction::Cooldown,
                    resume_pos_ms: self.last_good_pos_ms,
                    failover_count: self.failover_count,
                };
            }

            if self.failover_count >= MAX_FAILOVERS {
                self.last_advance_mono_ms = now_mono_ms;
                self.healthy_since_mono_ms = None;
                return WatchdogDecision {
                    action: WatchdogAction::GiveUp,
                    resume_pos_ms: self.last_good_pos_ms,
                    failover_count: self.failover_count,
                };
            }

            self.failover_count += 1;
            self.healthy_since_mono_ms = Some(now_mono_ms);
            self.last_failover_mono_ms = Some(now_mono_ms);
            return WatchdogDecision {
                action: WatchdogAction::Failover,
                resume_pos_ms: self.last_good_pos_ms,
                failover_count: self.failover_count,
            };
        }

        WatchdogDecision {
            action: WatchdogAction::Ok,
            resume_pos_ms: self.last_good_pos_ms,
            failover_count: self.failover_count,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlsVariant {
    pub url: String,
    pub bandwidth: u64,
    pub average_bandwidth: u64,
    pub width: u32,
    pub height: u32,
    pub audio: String,
    pub codecs: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HlsMaster {
    pub is_master: bool,
    pub variants: Vec<HlsVariant>,
    pub has_external_audio: bool,
    pub external_audio_groups: Vec<String>,
}

fn hls_attr_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"([A-Z0-9-]+)=("[^"]*"|[^,]*)"#).expect("valid HLS attr regex"))
}

fn parse_hls_attrs(attr_text: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    for cap in hls_attr_regex().captures_iter(attr_text) {
        let key = cap[1].to_ascii_uppercase();
        let raw_val = &cap[2];
        let cleaned = if raw_val.len() >= 2 && raw_val.starts_with('"') && raw_val.ends_with('"') {
            &raw_val[1..raw_val.len() - 1]
        } else {
            raw_val
        };
        out.insert(key, cleaned.to_owned());
    }
    out
}

fn parse_hls_resolution(val: &str) -> (u32, u32) {
    let lower = val.trim().to_ascii_lowercase();
    let Some((w_str, h_str)) = lower.split_once('x') else {
        return (0, 0);
    };
    let Ok(w) = w_str.trim().parse::<u32>() else {
        return (0, 0);
    };
    let Ok(h) = h_str.trim().parse::<u32>() else {
        return (0, 0);
    };
    if w > 0 && h > 0 { (w, h) } else { (0, 0) }
}

fn valid_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b <= 0x20) {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme();
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    parsed.host_str()?;
    Some(parsed.to_string())
}

pub fn parse_hls_master(manifest_text: &str, base_url: &str) -> HlsMaster {
    let trimmed = manifest_text.trim_start_matches('\u{feff}');
    let lines: Vec<&str> = trimmed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();

    if lines.is_empty() || !lines[0].starts_with("#EXTM3U") {
        return HlsMaster::default();
    }

    let base = Url::parse(base_url.trim()).ok();
    let mut saw_stream_inf = false;
    let mut has_external_audio = false;
    let mut ext_audio_groups = HashSet::new();
    let mut variants = Vec::new();
    let mut pending_inf: Option<std::collections::HashMap<String, String>> = None;

    for ln in &lines[1..] {
        if let Some(rest) = ln.strip_prefix("#EXT-X-MEDIA:") {
            let attrs = parse_hls_attrs(rest);
            let media_type = attrs
                .get("TYPE")
                .map(|s| s.to_ascii_uppercase())
                .unwrap_or_default();
            let uri = attrs.get("URI").map(String::as_str).unwrap_or("").trim();
            if media_type == "AUDIO" && !uri.is_empty() {
                has_external_audio = true;
                if let Some(grp) = attrs.get("GROUP-ID").map(|s| s.trim()).filter(|s| !s.is_empty())
                {
                    ext_audio_groups.insert(grp.to_owned());
                }
            }
            continue;
        }
        if let Some(rest) = ln.strip_prefix("#EXT-X-STREAM-INF:") {
            saw_stream_inf = true;
            pending_inf = Some(parse_hls_attrs(rest));
            continue;
        }
        if ln.starts_with('#') {
            continue;
        }
        if let Some(attrs) = pending_inf.take() {
            if ln.bytes().any(|b| b <= 0x20) {
                continue;
            }
            let resolved_url = match &base {
                Some(b) => b.join(ln).ok().and_then(|u| valid_http_url(u.as_str())),
                None => valid_http_url(ln),
            };
            let Some(url) = resolved_url else {
                continue;
            };
            let bw = attrs
                .get("BANDWIDTH")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let avg_bw = attrs
                .get("AVERAGE-BANDWIDTH")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let (width, height) = attrs
                .get("RESOLUTION")
                .map(|s| parse_hls_resolution(s))
                .unwrap_or((0, 0));

            variants.push(HlsVariant {
                url,
                bandwidth: if bw > 0 { bw } else { avg_bw },
                average_bandwidth: avg_bw,
                width,
                height,
                audio: attrs.get("AUDIO").cloned().unwrap_or_default().trim().to_owned(),
                codecs: attrs.get("CODECS").cloned().unwrap_or_default().trim().to_owned(),
            });
        }
    }

    let mut groups: Vec<String> = ext_audio_groups.into_iter().collect();
    groups.sort();

    HlsMaster {
        is_master: saw_stream_inf,
        variants,
        has_external_audio,
        external_audio_groups: groups,
    }
}

pub fn select_hls_variant(master: &HlsMaster, abr_cap: AbrCap) -> Option<String> {
    if !master.is_master || master.has_external_audio || master.variants.is_empty() {
        return None;
    }

    let cap_height: Option<u32> = match abr_cap {
        AbrCap::P720 => Some(720),
        AbrCap::P1080 => Some(1080),
        AbrCap::Unlimited => None,
    };

    let with_height: Vec<&HlsVariant> = master
        .variants
        .iter()
        .filter(|v| v.height > 0)
        .collect();

    let chosen: &HlsVariant = if with_height.is_empty() {
        master.variants.iter().max_by_key(|v| v.bandwidth)?
    } else if let Some(cap) = cap_height {
        let within_cap: Vec<&HlsVariant> = with_height
            .iter()
            .copied()
            .filter(|v| v.height <= cap)
            .collect();
        if !within_cap.is_empty() {
            within_cap
                .into_iter()
                .max_by_key(|v| (v.height, v.bandwidth))?
        } else {
            with_height
                .into_iter()
                .min_by_key(|v| (v.height, v.bandwidth))?
        }
    } else {
        with_height
            .into_iter()
            .max_by_key(|v| (v.height, v.bandwidth))?
    };

    if !chosen.audio.is_empty()
        && master
            .external_audio_groups
            .iter()
            .any(|g| g == &chosen.audio)
    {
        return None;
    }

    Some(chosen.url.clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamProtocol {
    Hls,
    Mpd,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamCandidate {
    pub host: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailsSpec {
    pub rows: u32,
    pub columns: u32,
    pub interval: u32,
    pub sheets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedStream {
    pub stream_url: String,
    pub host: String,
    pub protocol: StreamProtocol,
    pub drm_widevine: bool,
    pub license_url: Option<String>,
    pub thumbnails_playlist_url: Option<String>,
    pub thumbnails: Option<ThumbnailsSpec>,
    pub candidates: Vec<StreamCandidate>,
}

fn upgrade_http_to_https(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if let Some(rest) = trimmed.strip_prefix("http://") {
        Some(format!("https://{rest}"))
    } else if trimmed.starts_with("https://") {
        Some(trimmed.to_owned())
    } else {
        None
    }
}

fn extract_host(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default()
}

fn push_candidate_entry(
    entry: &Value,
    out: &mut Vec<StreamCandidate>,
    seen: &mut HashSet<String>,
) {
    let mut host = String::new();
    let mut full_url = String::new();

    if let Some(obj) = entry.as_object() {
        if let Some(host_val) = obj.get("host") {
            if let Some(hobj) = host_val.as_object() {
                host = hobj
                    .get("address")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_owned();
            } else if let Some(hstr) = host_val.as_str() {
                host = hstr.trim().to_owned();
            }
        }
        let u = obj
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if let Some(upgraded) = upgrade_http_to_https(u) {
            let parsed_host = extract_host(&upgraded);
            if !parsed_host.is_empty() {
                host = parsed_host;
            }
            full_url = upgraded;
        } else if !host.is_empty() && !u.is_empty() {
            let path = if u.starts_with('/') {
                u.to_owned()
            } else {
                format!("/{u}")
            };
            full_url = format!("https://{host}{path}");
        }
    } else if let Some(s) = entry.as_str()
        && let Some(upgraded) = upgrade_http_to_https(s)
    {
        host = extract_host(&upgraded);
        full_url = upgraded;
    }

    if !full_url.is_empty() && seen.insert(full_url.clone()) {
        out.push(StreamCandidate {
            host,
            url: full_url,
        });
    }
}

fn normalize_https_for_domains(url: &str, allowed_domains: &[&str]) -> Option<String> {
    let raw = url.trim();
    if raw.is_empty() || raw.bytes().any(|b| b <= 0x20) {
        return None;
    }
    let normalized = if let Some(rest) = raw.strip_prefix("//") {
        format!("https:{rest}")
    } else {
        raw.to_owned()
    };
    let parsed = Url::parse(&normalized).ok()?;
    let scheme = parsed.scheme();
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if !allowed_domains.is_empty()
        && !allowed_domains.iter().any(|d| {
            let domain = d.trim_start_matches('.').to_ascii_lowercase();
            host == domain || host.ends_with(&format!(".{domain}"))
        })
    {
        return None;
    }
    let mut out = parsed;
    let _ = out.set_scheme("https");
    Some(out.to_string())
}

pub fn parse_thumbnails_spec_for_domains(
    val: &Value,
    allowed_domains: &[&str],
) -> Option<ThumbnailsSpec> {
    let obj = val.as_object()?;
    let rows = obj.get("rows").and_then(Value::as_u64).filter(|&n| n > 0)? as u32;
    let columns = obj
        .get("columns")
        .or_else(|| obj.get("cols"))
        .and_then(Value::as_u64)
        .filter(|&n| n > 0)? as u32;
    let interval = obj
        .get("interval")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0)? as u32;

    let mut sheets = Vec::new();
    if let Some(arr) = obj.get("sheets").and_then(Value::as_array) {
        for item in arr {
            let candidate = item
                .as_object()
                .and_then(|o| o.get("image_url").or_else(|| o.get("url")))
                .and_then(Value::as_str)
                .or_else(|| item.as_str());
            if let Some(safe) =
                candidate.and_then(|u| normalize_https_for_domains(u, allowed_domains))
            {
                sheets.push(safe);
            }
        }
    } else if let Some(img) = obj.get("image_url").and_then(Value::as_str)
        && let Some(safe) = normalize_https_for_domains(img, allowed_domains)
    {
        sheets.push(safe);
    }

    if sheets.is_empty() {
        return None;
    }

    Some(ThumbnailsSpec {
        rows,
        columns,
        interval,
        sheets,
    })
}

/// Parses stream open/link JSON responses with mirror deduplication and host failover.
/// Inspects top-level `url` and `link_type` BEFORE nested `http_stream`.
pub fn parse_stream_link_response(
    doc: &Value,
    exclude_hosts: &[&str],
    allowed_thumb_domains: &[&str],
) -> Result<ResolvedStream, PlayerControlError> {
    let obj = doc.as_object().ok_or_else(|| PlayerControlError {
        code: CommandErrorCode::StreamUnavailable,
        message: "GetLink response must be a JSON object".to_owned(),
    })?;

    if obj.get("code").and_then(Value::as_i64) == Some(13) {
        return Err(PlayerControlError {
            code: CommandErrorCode::StreamUnavailable,
            message: "stream unavailable (code 13)".to_owned(),
        });
    }

    for field in ["result", "status"] {
        if let Some(val) = obj.get(field).and_then(Value::as_str)
            && !val.is_empty()
            && val != "OK"
        {
            return Err(PlayerControlError {
                code: CommandErrorCode::StreamUnavailable,
                message: format!("stream service returned {field}={val}"),
            });
        }
    }

    let mut candidates = Vec::new();
    let mut seen = HashSet::new();

    // Top-level `url` MUST be inspected before nested `http_stream` (commit 797b21b).
    if let Some(top_url) = obj.get("url").and_then(Value::as_str) {
        push_candidate_entry(&Value::String(top_url.to_owned()), &mut candidates, &mut seen);
    }
    if let Some(http_stream) = obj.get("http_stream")
        && http_stream.is_object()
    {
        push_candidate_entry(http_stream, &mut candidates, &mut seen);
    }
    for list_key in ["mirrors", "http_streams", "streams"] {
        if let Some(items) = obj.get(list_key).and_then(Value::as_array) {
            for item in items {
                push_candidate_entry(item, &mut candidates, &mut seen);
            }
        }
    }

    if candidates.is_empty() {
        return Err(PlayerControlError {
            code: CommandErrorCode::StreamUnavailable,
            message: "no playable stream candidates in GetLink response".to_owned(),
        });
    }

    let excluded: HashSet<String> = exclude_hosts
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();

    let picked = candidates
        .iter()
        .find(|c| !excluded.contains(&c.host.to_ascii_lowercase()))
        .unwrap_or(&candidates[0])
        .clone();

    // Top-level `link_type` takes priority before legacy `scheme`.
    let link_hint = obj
        .get("link_type")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| obj.get("scheme").and_then(Value::as_str))
        .unwrap_or("")
        .to_ascii_uppercase();

    let path_lower = picked
        .url
        .split('?')
        .next()
        .unwrap_or(&picked.url)
        .to_ascii_lowercase();

    let protocol = if link_hint.contains("DASH") || path_lower.ends_with(".mpd") {
        StreamProtocol::Mpd
    } else {
        StreamProtocol::Hls
    };

    let drm_type = obj
        .get("drm_type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_uppercase();
    let license_url = obj
        .get("license_server")
        .or_else(|| obj.get("license_url"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let drm_widevine = drm_type == "DRM_WIDEVINE" || license_url.is_some();

    let thumbs_obj = obj.get("thumbnails");
    let thumbnails =
        thumbs_obj.and_then(|v| parse_thumbnails_spec_for_domains(v, allowed_thumb_domains));
    let thumbnails_playlist_url = obj
        .get("thumbnails_playlist_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            thumbs_obj
                .and_then(|v| v.get("playlist_url"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        });

    Ok(ResolvedStream {
        stream_url: picked.url,
        host: picked.host,
        protocol,
        drm_widevine,
        license_url,
        thumbnails_playlist_url,
        thumbnails,
        candidates,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveEdgeResetOutcome {
    pub transitioned_to_live: bool,
    pub mode: PlaybackMode,
    pub speed: f64,
    pub abr_cap: AbrCap,
}

/// Evaluates the Archive -> Live auto-reset rule:
/// when `mode == PlaybackMode::Archive` and `live_edge_ms - position_ms <= 1500` (including
/// `position_ms >= live_edge_ms`), transition to `PlaybackMode::Live` at `speed = 1.0`
/// and restore `abr_cap` to `system_quality_cap`.
pub fn evaluate_live_edge_reset(
    mode: PlaybackMode,
    paused: bool,
    speed: f64,
    position_ms: i64,
    live_edge_ms: i64,
    current_abr_cap: AbrCap,
    system_quality_cap: AbrCap,
) -> LiveEdgeResetOutcome {
    if mode == PlaybackMode::Archive
        && !paused
        && speed >= 1.0
        && (live_edge_ms - position_ms) <= LIVE_EDGE_SNAP_THRESHOLD_MS
    {
        LiveEdgeResetOutcome {
            transitioned_to_live: true,
            mode: PlaybackMode::Live,
            speed: 1.0,
            abr_cap: system_quality_cap,
        }
    } else {
        LiveEdgeResetOutcome {
            transitioned_to_live: false,
            mode,
            speed,
            abr_cap: current_abr_cap,
        }
    }
}

/// Generic stream URL resolver implemented by provider app adapters.
pub trait StreamResolver: Send + Sync {
    fn resolve_channel_stream(&self, channel_id: &str, program_id: Option<&str>, exclude_hosts: &[String]) -> Result<ResolvedStream, PlayerControlError>;
    fn resolve_vod_stream(&self, content_id: &str, episode_id: Option<&str>, quality_cap: AbrCap, exclude_hosts: &[String]) -> Result<ResolvedStream, PlayerControlError>;
}

/// Maps wall-clock epoch ms to stream-relative offsets for mpv seek and `time-pos`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StreamTimeline {
    pub origin_wall_ms: i64,
    pub slot_start_wall_ms: Option<i64>,
    pub slot_end_wall_ms: Option<i64>,
}

impl StreamTimeline {
    pub const fn vod() -> Self {
        Self { origin_wall_ms: 0, slot_start_wall_ms: None, slot_end_wall_ms: None }
    }
    pub const fn live(live_start_wall_ms: i64) -> Self {
        Self { origin_wall_ms: live_start_wall_ms, slot_start_wall_ms: None, slot_end_wall_ms: None }
    }
    pub const fn archive(origin_wall_ms: i64, slot_start_wall_ms: Option<i64>, slot_end_wall_ms: Option<i64>) -> Self {
        Self { origin_wall_ms, slot_start_wall_ms, slot_end_wall_ms }
    }
    pub fn wall_to_stream_ms(&self, wall_ms: i64) -> i64 { (wall_ms - self.origin_wall_ms).max(0) }
    pub fn wall_to_stream_secs(&self, wall_ms: i64) -> f64 { self.wall_to_stream_ms(wall_ms) as f64 / 1000.0 }
    pub fn stream_to_wall_ms(&self, stream_ms: i64) -> i64 { self.origin_wall_ms.saturating_add(stream_ms.max(0)) }
    pub fn stream_secs_to_wall_ms(&self, stream_secs: f64) -> i64 {
        let ms = if stream_secs.is_finite() && stream_secs >= 0.0 { (stream_secs * 1000.0).round() as i64 } else { 0 };
        self.stream_to_wall_ms(ms)
    }
    pub fn slot_duration_ms(&self) -> Option<i64> {
        match (self.slot_start_wall_ms, self.slot_end_wall_ms) {
            (Some(start), Some(end)) if end > start => Some(end - start),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeekPlan {
    InStream { target_wall_ms: i64, stream_offset_ms: i64 },
    OpenArchiveSlot { program_id: Option<String>, slot_start_ms: i64, slot_end_ms: Option<i64>, target_wall_ms: i64, stream_offset_ms: i64 },
    SwitchToLive { live_edge_ms: i64 },
}

/// Plans whether a DVR wall-clock seek stays in-stream, opens another EPG slot, or snaps to Live.
pub fn plan_seek(
    current_mode: PlaybackMode,
    current_program_id: Option<&str>,
    timeline: &StreamTimeline,
    target_wall_ms: i64,
    live_edge_ms: i64,
    target_program: Option<&EpgProgram>,
) -> SeekPlan {
    if (current_mode == PlaybackMode::Live && target_wall_ms > live_edge_ms - LIVE_ARCHIVE_HYSTERESIS_MS)
        || (current_mode != PlaybackMode::Live && live_edge_ms - target_wall_ms <= LIVE_EDGE_SNAP_THRESHOLD_MS)
    {
        return SeekPlan::SwitchToLive { live_edge_ms };
    }
    if let Some(prog) = target_program {
        let same_slot = current_mode == PlaybackMode::Archive
            && current_program_id == Some(prog.id.as_str())
            && timeline.slot_start_wall_ms == Some(prog.start_ms);
        let stream_offset_ms = (target_wall_ms - prog.start_ms).max(0);
        if same_slot {
            SeekPlan::InStream { target_wall_ms, stream_offset_ms }
        } else {
            SeekPlan::OpenArchiveSlot {
                program_id: Some(prog.id.clone()),
                slot_start_ms: prog.start_ms,
                slot_end_ms: Some(prog.end_ms),
                target_wall_ms,
                stream_offset_ms,
            }
        }
    } else if current_mode == PlaybackMode::Archive && timeline.slot_start_wall_ms.is_none() && target_wall_ms >= timeline.origin_wall_ms {
        SeekPlan::InStream { target_wall_ms, stream_offset_ms: timeline.wall_to_stream_ms(target_wall_ms) }
    } else {
        SeekPlan::OpenArchiveSlot { program_id: None, slot_start_ms: target_wall_ms, slot_end_ms: None, target_wall_ms, stream_offset_ms: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotEndPlan {
    RolloverToArchive { program_id: String, slot_start_ms: i64, slot_end_ms: i64 },
    RolloverToLive { live_edge_ms: i64 },
    None,
}

/// Plans EPG archive slot rollover on natural slot EOF or boundary crossing.
pub fn plan_slot_end(
    mode: PlaybackMode,
    position_wall_ms: i64,
    live_edge_ms: i64,
    timeline: &StreamTimeline,
    next_program: Option<&EpgProgram>,
    eof_reached: bool,
) -> SlotEndPlan {
    if mode != PlaybackMode::Archive {
        return SlotEndPlan::None;
    }
    let at_slot_end = match timeline.slot_end_wall_ms {
        Some(end_ms) => position_wall_ms >= end_ms || (eof_reached && position_wall_ms >= end_ms - SLOT_END_MARGIN_MS),
        None => eof_reached && (live_edge_ms - position_wall_ms) <= SLOT_END_MARGIN_MS,
    };
    if !at_slot_end {
        return SlotEndPlan::None;
    }
    if let Some(next) = next_program {
        if next.start_ms >= live_edge_ms || (live_edge_ms - next.start_ms) <= LIVE_EDGE_SNAP_THRESHOLD_MS {
            return SlotEndPlan::RolloverToLive { live_edge_ms };
        }
        return SlotEndPlan::RolloverToArchive { program_id: next.id.clone(), slot_start_ms: next.start_ms, slot_end_ms: next.end_ms };
    }
    if (live_edge_ms - position_wall_ms) <= SLOT_END_MARGIN_MS {
        SlotEndPlan::RolloverToLive { live_edge_ms }
    } else {
        SlotEndPlan::None
    }
}

/// Picks the first mirror candidate whose host is not in `excluded_hosts`.
pub fn pick_next_mirror(candidates: &[StreamCandidate], excluded_hosts: &[String]) -> Option<StreamCandidate> {
    let excluded: HashSet<String> = excluded_hosts.iter().map(|h| h.trim().to_ascii_lowercase()).filter(|h| !h.is_empty()).collect();
    candidates.iter().find(|c| !excluded.contains(&c.host.to_ascii_lowercase())).cloned()
}

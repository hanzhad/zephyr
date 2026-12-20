//! YouTube video+audio stream URL extraction via Innertube `/player` response.

use serde_json::{Value, json};
use thiserror::Error;

pub const INNERTUBE_PLAYER_BASE: &str = "https://www.youtube.com/youtubei/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind { Progressive, Adaptive }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedYouTubeStream {
    pub video_id: String, pub title: String, pub video_url: String, pub audio_url: Option<String>,
    pub kind: StreamKind, pub video_mime: String, pub audio_mime: Option<String>,
    pub width: Option<u32>, pub height: Option<u32>, pub bitrate: Option<u64>,
    pub duration_secs: Option<u64>, pub is_live: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamPreferences { pub max_height: u32, pub prefer_h264: bool }

impl Default for StreamPreferences {
    fn default() -> Self { Self { max_height: 720, prefer_h264: true } }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StreamExtractError {
    #[error("invalid YouTube video id: {0}")] InvalidVideoId(String),
    #[error("YouTube player HTTP error: {0}")] Http(String),
    #[error("YouTube player response parse error: {0}")] Parse(String),
    #[error("YouTube video unplayable ({status}): {reason}")] Unplayable { status: String, reason: String },
    #[error("no playable YouTube stream found: {0}")] NoPlayableStream(String),
}

/// HTTP transport trait for YouTube Innertube `/player` requests.
pub trait InnertubePlayerHttp: Send + Sync {
    fn post_player(&self, url: &str, body: &Value) -> Result<(u16, Value), StreamExtractError>;
}

pub fn build_player_request(video_id: &str) -> (&'static str, Value) {
    ("player", json!({
        "videoId": video_id, "contentCheckOk": true, "racyCheckOk": true,
        "context": { "client": { "clientName": "ANDROID", "clientVersion": "19.09.37", "androidSdkVersion": 30, "hl": "en", "gl": "US" } }
    }))
}

pub fn extract_stream(http: &dyn InnertubePlayerHttp, video_id: &str, prefs: StreamPreferences) -> Result<ResolvedYouTubeStream, StreamExtractError> {
    let vid = video_id.trim();
    if vid.is_empty() || vid.len() > 64 || !vid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(StreamExtractError::InvalidVideoId(video_id.to_owned()));
    }
    let (ep, body) = build_player_request(vid);
    let (status, payload) = http.post_player(&format!("{INNERTUBE_PLAYER_BASE}/{ep}?prettyPrint=false"), &body)?;
    if status >= 400 { return Err(StreamExtractError::Http(format!("HTTP {status}"))); }
    parse_player_response(vid, &payload, prefs)
}

struct FormatEntry { url: String, mime: String, width: Option<u32>, height: Option<u32>, bitrate: Option<u64> }

fn parse_formats(items: Option<&Vec<Value>>) -> Vec<FormatEntry> {
    items.into_iter().flatten().filter_map(|i| {
        let url = i.get("url")?.as_str()?.trim();
        if url.is_empty() { return None; }
        Some(FormatEntry {
            url: url.to_owned(),
            mime: i.get("mimeType").and_then(Value::as_str).unwrap_or_default().to_owned(),
            width: i.get("width").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()),
            height: i.get("height").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()),
            bitrate: i.get("bitrate").and_then(Value::as_u64),
        })
    }).collect()
}

fn video_rank(e: &FormatEntry, p: StreamPreferences) -> (u8, u8, u32, u64) {
    let h = e.height.unwrap_or(0);
    let hs = if h <= p.max_height { h } else { u32::MAX.saturating_sub(h) };
    (u8::from(h > 0 && h <= p.max_height), u8::from(p.prefer_h264 && e.mime.contains("avc1")), hs, e.bitrate.unwrap_or(0))
}

pub fn parse_player_response(video_id: &str, payload: &Value, prefs: StreamPreferences) -> Result<ResolvedYouTubeStream, StreamExtractError> {
    let ps = payload.get("playabilityStatus").ok_or_else(|| StreamExtractError::Parse("missing playabilityStatus".into()))?;
    let status = ps.get("status").and_then(Value::as_str).unwrap_or("UNKNOWN");
    if status != "OK" {
        let reason = ps.get("reason").and_then(Value::as_str).unwrap_or("video is not playable").to_owned();
        return Err(StreamExtractError::Unplayable { status: status.to_owned(), reason });
    }
    let d = payload.get("videoDetails");
    let title = d.and_then(|v| v.get("title")).and_then(Value::as_str).unwrap_or_default().to_owned();
    let duration_secs = d.and_then(|v| v.get("lengthSeconds")).and_then(Value::as_str).and_then(|s| s.parse().ok());
    let is_live = d.and_then(|v| v.get("isLiveContent")).and_then(Value::as_bool).unwrap_or(false);
    let sd = payload.get("streamingData").ok_or_else(|| StreamExtractError::NoPlayableStream("missing streamingData".into()))?;
    let prog = parse_formats(sd.get("formats").and_then(Value::as_array));
    let adapt = parse_formats(sd.get("adaptiveFormats").and_then(Value::as_array));
    let best_p = prog.iter().filter(|f| f.mime.starts_with("video/")).max_by_key(|f| video_rank(f, prefs));
    let best_v = adapt.iter().filter(|f| f.mime.starts_with("video/")).max_by_key(|f| video_rank(f, prefs));
    let best_a = adapt.iter().filter(|f| f.mime.starts_with("audio/")).max_by_key(|f| (u8::from(f.mime.contains("mp4a")), f.bitrate.unwrap_or(0)));

    let pick_adapt = match (best_p, best_v, best_a) {
        (Some(p), Some(v), Some(_)) => {
            let (pr, vr) = (video_rank(p, prefs), video_rank(v, prefs));
            (vr.0, vr.1, vr.2) > (pr.0, pr.1, pr.2)
        }
        (None, Some(_), Some(_)) => true,
        _ => false,
    };
    let build = |v: &FormatEntry, a: Option<&FormatEntry>, kind| ResolvedYouTubeStream {
        video_id: video_id.into(), title: title.clone(), video_url: v.url.clone(),
        audio_url: a.map(|x| x.url.clone()), kind, video_mime: v.mime.clone(),
        audio_mime: a.map(|x| x.mime.clone()), width: v.width, height: v.height,
        bitrate: v.bitrate, duration_secs, is_live,
    };
    if pick_adapt && let (Some(v), Some(a)) = (best_v, best_a) { return Ok(build(v, Some(a), StreamKind::Adaptive)); }
    if let Some(p) = best_p { return Ok(build(p, None, StreamKind::Progressive)); }
    if let Some(hls) = sd.get("hlsManifestUrl").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        let f = FormatEntry { url: hls.into(), mime: "application/vnd.apple.mpegurl".into(), width: None, height: None, bitrate: None };
        let mut s = build(&f, None, StreamKind::Progressive); s.is_live = true; return Ok(s);
    }
    Err(StreamExtractError::NoPlayableStream("no direct progressive, adaptive, or HLS stream URL".into()))
}

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tvos_protocol::{
    AbrCap, CatalogMetaOption, ChannelSummary, CoreEvent, EpgProgram, LocaleCode, ResumePosition,
    SourceApp, VodCatalogItem, VodEpisode, VodKind, VodSeason,
};
use tvos_store::{StateStore, normalize_image_uri};

use crate::error::ServiceError;
use crate::live_client::sanitize_channels_doc;
use crate::store::{SweetStore, day_key_from_ts, strip_programme_prefix};

pub const CONFIG_TTL_SECS: u64 = 1800;
pub const MOVIE_INFO_CHUNK_SIZE: usize = 50;
pub const CHANNELS_FRESH_TTL_SECS: i64 = 900;
pub const CHANNELS_SWR_WINDOW_SECS: i64 = 7200;
pub const LIVE_EPG_FRESH_TTL_SECS: i64 = 180;
pub const LIVE_EPG_SWR_WINDOW_SECS: i64 = 900;
pub const ARCHIVE_EPG_FRESH_TTL_SECS: i64 = 21_600;
pub const ARCHIVE_EPG_SWR_WINDOW_SECS: i64 = 86_400;
pub const SECTION_CACHE_TTL_SECS: i64 = 600;
pub const SECTION_SWR_MAX_AGE_SECS: i64 = 3600;
pub const VOD_DETAIL_FRESH_TTL_SECS: i64 = 900;
pub const VOD_DETAIL_SWR_WINDOW_SECS: i64 = 7200;
pub const SEARCH_FRESH_TTL_SECS: i64 = 120;
pub const SEARCH_SWR_WINDOW_SECS: i64 = 300;
const MAX_VOD_DETAIL_CACHE_ENTRIES: usize = 100;
const MAX_SEARCH_CACHE_ENTRIES: usize = 32;
pub const UHD_GENRE_ID: i64 = 57;
pub const UHD_CATEGORY_ID: i64 = 24;
pub const SORT_MODE_IDS: &[i64] = &[1, 2, 3, 5, 6];
pub const SWEETTV_IMAGE_HOSTS: &[&str] = &[
    "img.sweet.tv",
    "images.sweet.tv",
    "cdn.sweet.tv",
    "static.sweet.tv",
    "*.sweet.tv",
    "sweet.tv",
];
const WATCHED_MARGIN_MS: i64 = 30_000;
const MAX_FILTER_SCAN_CHUNKS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SweetClientError {
    #[error("authentication error")]
    Auth,
    #[error("network error: {0}")]
    Network(String),
    #[error("service error: {0}")]
    Service(String),
    #[error("format error: {0}")]
    Format(String),
}

impl From<SweetClientError> for ServiceError {
    fn from(value: SweetClientError) -> Self {
        match value {
            SweetClientError::Auth => Self::Auth("SWEET.TV rejected credentials".to_owned()),
            SweetClientError::Network(m) => Self::Network(m),
            SweetClientError::Service(m) => Self::Service(m),
            SweetClientError::Format(m) => Self::Format(m),
        }
    }
}

pub trait SweetHttpClient: Send + Sync {
    fn post_json(
        &self,
        method: &str,
        body: &Value,
        lang: LocaleCode,
    ) -> Result<Value, SweetClientError>;
}

impl SweetHttpClient for Arc<dyn SweetHttpClient> {
    fn post_json(
        &self,
        method: &str,
        body: &Value,
        lang: LocaleCode,
    ) -> Result<Value, SweetClientError> {
        (**self).post_json(method, body, lang)
    }
}

/// 9-tab SWEET.TV channel taxonomy matching `tvos-client/apps/tv-shell/src/utils/channels.ts`.
pub fn sweettv_channel_tabs(locale: LocaleCode) -> Vec<CatalogMetaOption> {
    let entries: &[(&str, &str)] = match locale {
        LocaleCode::Ru => &[
            ("main", "Основные"),
            ("g:cinema", "Кино и сериалы"),
            ("g:knowledge", "Познавательные"),
            ("g:kids", "Детские"),
            ("g:sport", "Спорт"),
            ("g:news", "Новости"),
            ("g:music", "Музыка"),
            ("fast", "24/7"),
            ("all", "Все"),
        ],
        LocaleCode::Uk => &[
            ("main", "Основні"),
            ("g:cinema", "Кіно та серіали"),
            ("g:knowledge", "Пізнавальні"),
            ("g:kids", "Дитячі"),
            ("g:sport", "Спорт"),
            ("g:news", "Новини"),
            ("g:music", "Музика"),
            ("fast", "24/7"),
            ("all", "Усі"),
        ],
        LocaleCode::En => &[
            ("main", "Main"),
            ("g:cinema", "Movies & Series"),
            ("g:knowledge", "Knowledge"),
            ("g:kids", "Kids"),
            ("g:sport", "Sport"),
            ("g:news", "News"),
            ("g:music", "Music"),
            ("fast", "24/7"),
            ("all", "All"),
        ],
    };
    entries
        .iter()
        .map(|&(id, label)| CatalogMetaOption {
            id: id.to_owned(),
            label: label.to_owned(),
        })
        .collect()
}

pub fn strip_cloudflare_image_proxy(url: &str) -> String {
    let cleaned = normalize_image_uri(url);
    let trimmed = cleaned.trim();
    if let Some(rest) = trimmed.strip_prefix("//") {
        format!("https://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("https://{rest}")
    } else if trimmed.starts_with("https://") || trimmed.starts_with("cache://") {
        trimmed.to_owned()
    } else {
        String::new()
    }
}

pub fn resolve_hero_artwork(
    banner_url: Option<&str>,
    original_banner_url: Option<&str>,
    horizontal_poster_url: Option<&str>,
    poster_url: Option<&str>,
) -> String {
    [
        banner_url,
        original_banner_url,
        horizontal_poster_url,
        poster_url,
    ]
    .into_iter()
    .flatten()
    .map(strip_cloudflare_image_proxy)
    .find(|s| !s.is_empty())
    .unwrap_or_default()
}

fn uhd_title_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b(?:4k|uhd)\b").expect("valid uhd title regex"))
}

fn hd_suffix_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(.*?)\s+HD$").expect("valid hd suffix regex"))
}

pub fn is_uhd_channel(ch: &ChannelSummary) -> bool {
    if uhd_title_regex().is_match(&ch.title) {
        return true;
    }
    if let Some(ref cats) = ch.categories {
        return cats.iter().any(|c| {
            let lower = c.trim().to_ascii_lowercase();
            lower == "24" || lower.contains("ultra hd") || lower == "uhd"
        });
    }
    false
}

/// Filters 4K/UHD channels unless `quality_cap == AbrCap::Unlimited` and hides `<name>` SD twins
/// when `<name> HD` is present, matching `tvos-client` `filterAndDeduplicateChannels`.
pub fn filter_and_deduplicate_channels(
    channels: &[ChannelSummary],
    quality_cap: AbrCap,
    category_id: &str,
    query: &str,
) -> Vec<ChannelSummary> {
    let after_cap: Vec<ChannelSummary> = if quality_cap == AbrCap::Unlimited {
        channels.to_vec()
    } else {
        channels
            .iter()
            .filter(|ch| !is_uhd_channel(ch))
            .cloned()
            .collect()
    };

    let hd_rx = hd_suffix_regex();
    let mut hd_bases = HashSet::new();
    for ch in &after_cap {
        let trimmed = ch.title.trim();
        if let Some(caps) = hd_rx.captures(trimmed)
            && let Some(base) = caps.get(1)
        {
            let norm = base.as_str().trim().to_lowercase();
            if !norm.is_empty() {
                hd_bases.insert(norm);
            }
        }
    }

    let mut deduped: Vec<ChannelSummary> = after_cap
        .into_iter()
        .filter(|ch| {
            let trimmed = ch.title.trim();
            if hd_rx.is_match(trimmed) {
                true
            } else {
                !hd_bases.contains(&trimmed.to_lowercase())
            }
        })
        .collect();

    if !category_id.is_empty() && category_id != "all" {
        deduped.retain(|ch| {
            ch.categories
                .as_ref()
                .is_some_and(|cats| cats.iter().any(|c| c == category_id))
        });
    }

    let q = query.trim().to_lowercase();
    if !q.is_empty() {
        deduped.retain(|ch| {
            ch.title.to_lowercase().contains(&q) || ch.number.to_string().contains(&q)
        });
    }

    deduped
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SweetConfig {
    pub genres: Vec<CatalogMetaOption>,
    pub sort_modes: Vec<CatalogMetaOption>,
    pub countries: BTreeMap<i64, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NextUpMode {
    Resume,
    Next,
    Start,
    Watched,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextUpInfo {
    pub season_index: usize,
    pub season_number: u32,
    pub episode: VodEpisode,
    pub resume_position_ms: i64,
    pub mode: NextUpMode,
}

/// Resolves the next playable episode for a series/show (`Resume` > `Next` > `Start` > `Watched`),
/// skipping `coming_soon` episodes.
pub fn resolve_next_up(
    item: &VodCatalogItem,
    resume_positions: &BTreeMap<String, ResumePosition>,
) -> Option<NextUpInfo> {
    let seasons = item.seasons.as_ref()?;
    if seasons.is_empty() {
        return None;
    }

    struct Entry<'a> {
        si: usize,
        ei: usize,
        season_num: u32,
        ep: &'a VodEpisode,
        pos_ms: i64,
        watched: bool,
        updated_at_ms: i64,
    }

    let mut playable = Vec::new();
    for (si, s) in seasons.iter().enumerate() {
        for (ei, ep) in s.episodes.iter().enumerate() {
            if ep.coming_soon == Some(true) || ep.duration_ms <= 0 {
                continue;
            }
            let rec = resume_positions.get(&format!("vod:{}:{}", item.id, ep.id));
            let raw_pos = rec.map(|r| r.position_ms.max(0)).unwrap_or(0);
            let dur = rec
                .map(|r| r.duration_ms)
                .filter(|&d| d > 0)
                .unwrap_or(ep.duration_ms);
            let watched = dur > 0 && raw_pos >= (dur - WATCHED_MARGIN_MS).max(1);
            playable.push(Entry {
                si,
                ei,
                season_num: s.number,
                ep,
                pos_ms: if watched { 0 } else { raw_pos },
                watched,
                updated_at_ms: rec.map(|r| r.updated_at_ms).unwrap_or(0),
            });
        }
    }

    if playable.is_empty() {
        return None;
    }

    if let Some(chosen) = playable
        .iter()
        .filter(|e| e.pos_ms > 0 && !e.watched)
        .max_by_key(|e| (e.updated_at_ms, e.si, e.ei))
    {
        return Some(NextUpInfo {
            season_index: chosen.si,
            season_number: chosen.season_num,
            episode: chosen.ep.clone(),
            resume_position_ms: chosen.pos_ms,
            mode: NextUpMode::Resume,
        });
    }

    if let Some((last_idx, last_watched)) = playable
        .iter()
        .enumerate()
        .filter(|(_, e)| e.watched)
        .max_by_key(|(_, e)| (e.updated_at_ms, e.si, e.ei))
    {
        for next in playable.iter().skip(last_idx + 1) {
            if !next.watched {
                return Some(NextUpInfo {
                    season_index: next.si,
                    season_number: next.season_num,
                    episode: next.ep.clone(),
                    resume_position_ms: 0,
                    mode: NextUpMode::Next,
                });
            }
        }
        return Some(NextUpInfo {
            season_index: last_watched.si,
            season_number: last_watched.season_num,
            episode: last_watched.ep.clone(),
            resume_position_ms: 0,
            mode: NextUpMode::Watched,
        });
    }

    let first = &playable[0];
    Some(NextUpInfo {
        season_index: first.si,
        season_number: first.season_num,
        episode: first.ep.clone(),
        resume_position_ms: 0,
        mode: NextUpMode::Start,
    })
}

/// Normalizes season episodes using `duration > 0` as the authoritative released indicator
/// (ignoring `playable_episode_ids`) and collapsing unreleased `duration == 0` stubs to at most
/// one `coming_soon` entry per season.
pub fn filter_released_episodes(raw_episodes: &[Value]) -> Vec<VodEpisode> {
    let mut candidates: Vec<(u32, usize, i64, &Value)> = Vec::new();
    let mut has_explicit_number = false;

    for (orig_idx, ep) in raw_episodes.iter().enumerate() {
        let Some(obj) = ep.as_object() else {
            continue;
        };
        if obj.get("available").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(ep_id) = obj.get("id").and_then(parse_i64).filter(|&id| id > 0) else {
            continue;
        };
        let ep_num = obj
            .get("number")
            .and_then(parse_i64)
            .filter(|&n| n > 0)
            .unwrap_or(0) as u32;
        if ep_num > 0 {
            has_explicit_number = true;
        }
        candidates.push((ep_num, orig_idx, ep_id, ep));
    }

    if has_explicit_number {
        candidates.sort_by_key(|c| (c.0, c.1));
    }

    let mut out = Vec::new();
    let mut soon_added = false;
    for (idx, (ep_num, _orig, ep_id, ep)) in candidates.into_iter().enumerate() {
        let dur_s = ep
            .get("duration")
            .and_then(parse_i64)
            .unwrap_or(0)
            .max(0);
        let num = if ep_num > 0 { ep_num } else { (idx + 1) as u32 };
        let title = ep
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        let poster_uri = ep
            .get("preview_url")
            .or_else(|| ep.get("image_url"))
            .and_then(Value::as_str)
            .map(strip_cloudflare_image_proxy)
            .filter(|s| !s.is_empty());

        if dur_s > 0 {
            out.push(VodEpisode {
                id: ep_id.to_string(),
                number: num,
                title,
                duration_ms: dur_s.saturating_mul(1000),
                poster_uri,
                coming_soon: None,
            });
        } else if !soon_added {
            soon_added = true;
            out.push(VodEpisode {
                id: ep_id.to_string(),
                number: num,
                title,
                duration_ms: 0,
                poster_uri,
                coming_soon: Some(true),
            });
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SweetLinkProtocol {
    Hls,
    Dash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedVodLink {
    pub url: String,
    pub protocol: SweetLinkProtocol,
    pub license_url: Option<String>,
}

/// Strictly uncached `MovieService/GetLink.json` parser inspecting top-level `url` and
/// `link_type` BEFORE nested `http_stream` and `scheme`.
pub fn parse_get_link_json(doc: &Value) -> Result<ResolvedVodLink, ServiceError> {
    let obj = doc
        .as_object()
        .ok_or_else(|| ServiceError::Format("GetLink response must be an object".to_owned()))?;

    if let Some(status) = obj.get("status").and_then(Value::as_str)
        && !status.is_empty()
        && status != "OK"
    {
        return Err(ServiceError::Service(format!(
            "GetLink returned status={status}"
        )));
    }

    let top_url = obj
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(upgrade_https);

    let stream_url = if let Some(u) = top_url {
        u
    } else if let Some(hs) = obj.get("http_stream").and_then(Value::as_object) {
        let path = hs
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let host = hs
            .get("host")
            .and_then(|h| h.get("address"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if let Some(u) = upgrade_https(path) {
            u
        } else if !host.is_empty() && !path.is_empty() {
            let clean_path = if path.starts_with('/') {
                path.to_owned()
            } else {
                format!("/{path}")
            };
            format!("https://{host}{clean_path}")
        } else {
            return Err(ServiceError::NotFound(
                "no stream URL in GetLink response".to_owned(),
            ));
        }
    } else {
        return Err(ServiceError::NotFound(
            "no stream URL in GetLink response".to_owned(),
        ));
    };

    // Inspect top-level `link_type` BEFORE `scheme`
    let link_type = obj
        .get("link_type")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| obj.get("scheme").and_then(Value::as_str))
        .unwrap_or("")
        .to_ascii_uppercase();

    let path_lower = stream_url
        .split('?')
        .next()
        .unwrap_or(&stream_url)
        .to_ascii_lowercase();
    let protocol = if link_type.contains("DASH") || path_lower.ends_with(".mpd") {
        SweetLinkProtocol::Dash
    } else {
        SweetLinkProtocol::Hls
    };

    let license_url = obj
        .get("license_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    Ok(ResolvedVodLink {
        url: stream_url,
        protocol,
        license_url,
    })
}

pub fn video_quality_id(cap: AbrCap) -> u8 {
    match cap {
        AbrCap::P720 => 1,
        AbrCap::P1080 => 2,
        AbrCap::Unlimited => 3,
    }
}

struct ConfigCache {
    fetched_at: Instant,
    config: SweetConfig,
}

struct ExcludedGenresCache {
    fetched_at: Instant,
    ids: HashSet<i64>,
}

fn clone_service_error(err: &ServiceError) -> ServiceError {
    match err {
        ServiceError::Auth(m) => ServiceError::Auth(m.clone()),
        ServiceError::Network(m) => ServiceError::Network(m.clone()),
        ServiceError::Service(m) => ServiceError::Service(m.clone()),
        ServiceError::Format(m) => ServiceError::Format(m.clone()),
        ServiceError::InvalidArgument(m) => ServiceError::InvalidArgument(m.clone()),
        ServiceError::NotFound(m) => ServiceError::NotFound(m.clone()),
        ServiceError::OutOfWindow(m) => ServiceError::OutOfWindow(m.clone()),
        ServiceError::SecretRefused(s) => ServiceError::SecretRefused(s.clone()),
        other => ServiceError::Service(other.to_string()),
    }
}

struct SingleFlightSlot<V> {
    result: Mutex<Option<Result<V, ServiceError>>>,
    cv: Condvar,
}

struct SingleFlightGuard<K: Eq + Hash + Clone, V: Clone> {
    inflight: Arc<Mutex<HashMap<K, Arc<SingleFlightSlot<V>>>>>,
    key: K,
    slot: Arc<SingleFlightSlot<V>>,
    completed: bool,
}

impl<K: Eq + Hash + Clone, V: Clone> Drop for SingleFlightGuard<K, V> {
    fn drop(&mut self) {
        if let Ok(mut map) = self.inflight.lock() {
            map.remove(&self.key);
        }
        if !self.completed {
            if let Ok(mut res) = self.slot.result.lock()
                && res.is_none()
            {
                *res = Some(Err(ServiceError::Service(
                    "inflight request aborted".to_owned(),
                )));
            }
            self.slot.cv.notify_all();
        }
    }
}

struct SingleFlight<K: Eq + Hash + Clone, V: Clone> {
    inflight: Arc<Mutex<HashMap<K, Arc<SingleFlightSlot<V>>>>>,
}

impl<K: Eq + Hash + Clone, V: Clone> Default for SingleFlight<K, V> {
    fn default() -> Self {
        Self {
            inflight: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl<K: Eq + Hash + Clone, V: Clone> SingleFlight<K, V> {
    fn run<F>(&self, key: K, work: F) -> Result<V, ServiceError>
    where
        F: FnOnce() -> Result<V, ServiceError>,
    {
        let (slot, is_leader) = {
            let mut map = self.inflight.lock().expect("singleflight lock");
            if let Some(existing) = map.get(&key) {
                (Arc::clone(existing), false)
            } else {
                let s = Arc::new(SingleFlightSlot {
                    result: Mutex::new(None),
                    cv: Condvar::new(),
                });
                map.insert(key.clone(), Arc::clone(&s));
                (s, true)
            }
        };

        if !is_leader {
            let mut guard = slot.result.lock().expect("singleflight slot lock");
            while guard.is_none() {
                guard = slot.cv.wait(guard).expect("singleflight cv wait");
            }
            return match guard.as_ref().expect("result set") {
                Ok(v) => Ok(v.clone()),
                Err(e) => Err(clone_service_error(e)),
            };
        }

        let mut guard = SingleFlightGuard {
            inflight: Arc::clone(&self.inflight),
            key,
            slot: Arc::clone(&slot),
            completed: false,
        };
        let outcome = work();
        {
            let mut res = slot.result.lock().expect("singleflight slot lock");
            *res = Some(match &outcome {
                Ok(v) => Ok(v.clone()),
                Err(e) => Err(clone_service_error(e)),
            });
        }
        guard.completed = true;
        drop(guard);
        slot.cv.notify_all();
        outcome
    }
}

#[derive(Debug, Clone)]
pub enum CatalogCacheLookup {
    Fresh(CoreEvent),
    Stale { event: CoreEvent },
    Miss,
}

#[derive(Debug, Clone)]
pub enum VodDetailCacheLookup {
    Fresh {
        item: VodCatalogItem,
        fetched_at_ms: i64,
    },
    Stale {
        item: VodCatalogItem,
        fetched_at_ms: i64,
    },
    Miss,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SectionCacheKey {
    section: String,
    locale: LocaleCode,
    filter_key: String,
    sort_id: i64,
    query_key: String,
    page_key: String,
    quality_cap: AbrCap,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct VodDetailCacheKey {
    item_id: String,
    locale: LocaleCode,
    quality_cap: AbrCap,
}

#[derive(Debug, Clone)]
struct CachedVodDetail {
    item: VodCatalogItem,
    fetched_at_s: i64,
    last_used_seq: u64,
}

#[derive(Debug, Clone)]
struct CachedSectionPayload {
    event: CoreEvent,
    fetched_at_s: i64,
    last_used_seq: u64,
}

fn section_ttls(section: &str) -> (i64, i64) {
    match section {
        "channels" => (CHANNELS_FRESH_TTL_SECS, CHANNELS_SWR_WINDOW_SECS),
        "search" => (SEARCH_FRESH_TTL_SECS, SEARCH_SWR_WINDOW_SECS),
        _ => (SECTION_CACHE_TTL_SECS, SECTION_SWR_MAX_AGE_SECS),
    }
}

fn stamp_catalog_event(
    mut event: CoreEvent,
    filter: Option<&str>,
    sort: Option<&str>,
    query: Option<&str>,
    stale: bool,
    revalidating: bool,
    fetched_at_ms: i64,
) -> CoreEvent {
    if let CoreEvent::CatalogSlice {
        filter: ref mut ev_filter,
        sort: ref mut ev_sort,
        query: ref mut ev_query,
        stale: ref mut ev_stale,
        revalidating: ref mut ev_reval,
        fetched_at_ms: ref mut ev_fetched,
        ..
    } = event
    {
        *ev_filter = filter
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        *ev_sort = sort
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        *ev_query = query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        *ev_stale = Some(stale);
        *ev_reval = Some(revalidating);
        *ev_fetched = Some(fetched_at_ms);
    }
    event
}

fn locale_key_str(locale: LocaleCode) -> &'static str {
    match locale {
        LocaleCode::Ru => "ru",
        LocaleCode::Uk => "uk",
        LocaleCode::En => "en",
    }
}

fn cap_key_str(cap: AbrCap) -> &'static str {
    match cap {
        AbrCap::P720 => "720p",
        AbrCap::P1080 => "1080p",
        AbrCap::Unlimited => "unlimited",
    }
}

fn slice_catalog_event(event: &CoreEvent, offset: usize, limit: usize) -> Option<CoreEvent> {
    let CoreEvent::CatalogSlice {
        source,
        section,
        folder_id,
        items,
        total,
        genres,
        sort_modes,
        categories,
        request_id,
        filter,
        sort,
        query,
        stale,
        revalidating,
        fetched_at_ms,
        ..
    } = event
    else {
        return None;
    };
    if offset > items.len() {
        return None;
    }
    let end = (offset + limit).min(items.len());
    let sliced = items[offset..end].to_vec();
    Some(CoreEvent::CatalogSlice {
        source: *source,
        section: section.clone(),
        folder_id: folder_id.clone(),
        items: sliced,
        total: *total,
        offset,
        genres: genres.clone(),
        sort_modes: sort_modes.clone(),
        categories: categories.clone(),
        request_id: *request_id,
        filter: filter.clone(),
        sort: sort.clone(),
        query: query.clone(),
        stale: *stale,
        revalidating: *revalidating,
        fetched_at_ms: *fetched_at_ms,
    })
}

fn is_all_filter_for_section(section: &str, raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        return true;
    }
    if let Some(gid) = parse_genre_filter_id(trimmed) {
        return match section {
            "movies" | "shows" => gid <= 0 || gid == 61,
            "series" => gid <= 0 || gid == 1 || gid == 61,
            _ => gid <= 0,
        };
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn build_section_cache_key(
    section: &str,
    filter: Option<&str>,
    sort: Option<&str>,
    query: Option<&str>,
    offset: usize,
    effective_limit: usize,
    quality_cap: AbrCap,
    locale: LocaleCode,
) -> SectionCacheKey {
    let trimmed_filter = filter.map(str::trim).filter(|s| !s.is_empty());
    let filter_key = match (section, trimmed_filter) {
        ("channels", Some(f)) => f.to_owned(),
        ("channels", None) => "all".to_owned(),
        (_, Some(f)) if !is_all_filter_for_section(section, f) => f.to_owned(),
        _ => String::new(),
    };
    let query_key = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .unwrap_or_default();
    SectionCacheKey {
        section: section.to_owned(),
        locale,
        filter_key,
        sort_id: parse_sort_id(sort),
        query_key,
        page_key: format!("{offset}:{effective_limit}"),
        quality_cap,
    }
}

fn swr_key_for_section(key: &SectionCacheKey) -> String {
    format!(
        "sweettv:section:{}:{}:{}:{}:{}:{}",
        key.section,
        locale_key_str(key.locale),
        key.filter_key,
        key.sort_id,
        key.page_key,
        cap_key_str(key.quality_cap),
    )
}

fn swr_key_for_vod_detail(key: &VodDetailCacheKey) -> String {
    format!(
        "sweettv:vod:{}:{}:{}",
        key.item_id,
        locale_key_str(key.locale),
        cap_key_str(key.quality_cap),
    )
}

pub struct SweetTvService<C: SweetHttpClient> {
    client: Arc<C>,
    sweet_store: Arc<SweetStore>,
    state_store: Option<Arc<StateStore>>,
    config_cache: Arc<Mutex<HashMap<LocaleCode, ConfigCache>>>,
    config_flight: Arc<SingleFlight<LocaleCode, SweetConfig>>,
    excluded_genres_cache: Arc<Mutex<HashMap<LocaleCode, ExcludedGenresCache>>>,
    excluded_genres_flight: Arc<SingleFlight<LocaleCode, HashSet<i64>>>,
    channels_flight: Arc<SingleFlight<LocaleCode, Value>>,
    epg_day_flight: Arc<SingleFlight<(String, String, LocaleCode), Vec<EpgProgram>>>,
    section_cache: Arc<RwLock<HashMap<SectionCacheKey, CachedSectionPayload>>>,
    search_cache: Arc<RwLock<HashMap<SectionCacheKey, CachedSectionPayload>>>,
    catalog_flight: Arc<SingleFlight<SectionCacheKey, CoreEvent>>,
    vod_detail_cache: Arc<RwLock<HashMap<VodDetailCacheKey, CachedVodDetail>>>,
    vod_detail_flight: Arc<SingleFlight<VodDetailCacheKey, VodCatalogItem>>,
    lru_seq: Arc<std::sync::atomic::AtomicU64>,
}

impl<C: SweetHttpClient> SweetTvService<C> {
    pub fn new(client: C, sweet_store: Arc<SweetStore>) -> Self {
        Self::build(client, sweet_store, None)
    }

    pub fn with_state_store(
        client: C,
        sweet_store: Arc<SweetStore>,
        state_store: Arc<StateStore>,
    ) -> Self {
        Self::build(client, sweet_store, Some(state_store))
    }

    fn build(
        client: C,
        sweet_store: Arc<SweetStore>,
        state_store: Option<Arc<StateStore>>,
    ) -> Self {
        Self {
            client: Arc::new(client),
            sweet_store,
            state_store,
            config_cache: Arc::new(Mutex::new(HashMap::new())),
            config_flight: Arc::new(SingleFlight::default()),
            excluded_genres_cache: Arc::new(Mutex::new(HashMap::new())),
            excluded_genres_flight: Arc::new(SingleFlight::default()),
            channels_flight: Arc::new(SingleFlight::default()),
            epg_day_flight: Arc::new(SingleFlight::default()),
            section_cache: Arc::new(RwLock::new(HashMap::new())),
            search_cache: Arc::new(RwLock::new(HashMap::new())),
            catalog_flight: Arc::new(SingleFlight::default()),
            vod_detail_cache: Arc::new(RwLock::new(HashMap::new())),
            vod_detail_flight: Arc::new(SingleFlight::default()),
            lru_seq: Arc::new(std::sync::atomic::AtomicU64::new(1)),
        }
    }

    fn next_lru_seq(&self) -> u64 {
        self.lru_seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    pub fn sweet_store(&self) -> &SweetStore {
        &self.sweet_store
    }

    pub fn client(&self) -> &C {
        &self.client
    }

    pub fn cached_section_count(&self) -> usize {
        self.section_cache.read().map(|g| g.len()).unwrap_or(0)
    }

    /// Clear locale-dependent caches (`ConfigCache`, excluded genres, sections, search, VOD detail, EPG days).
    pub fn invalidate_for_locale_change(&self) {
        if let Ok(mut g) = self.config_cache.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.excluded_genres_cache.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.section_cache.write() {
            g.clear();
        }
        if let Ok(mut g) = self.search_cache.write() {
            g.clear();
        }
        if let Ok(mut g) = self.vod_detail_cache.write() {
            g.clear();
        }
        let _ = self.sweet_store.delete_swr_prefix("sweettv:");
        let _ = self.sweet_store.clear_epg_day_metadata();
    }

    /// Clear VOD detail cache (e.g. when `quality_cap` changes).
    pub fn invalidate_vod_detail_cache(&self) {
        if let Ok(mut g) = self.vod_detail_cache.write() {
            g.clear();
        }
        let _ = self.sweet_store.delete_swr_prefix("sweettv:vod:");
    }

    /// Clear cached entries for a specific section (e.g. `"channels"`, `"favourites"`, `"continue"`).
    pub fn invalidate_section(&self, section: &str) {
        if let Ok(mut g) = self.section_cache.write() {
            g.retain(|k, _| k.section != section);
        }
        let _ = self
            .sweet_store
            .delete_swr_prefix(&format!("sweettv:section:{section}:"));
    }

    /// Fetches and caches `MovieService/GetConfiguration.json` per `locale` with singleflight coalescing.
    pub fn get_configuration(&self, locale: LocaleCode) -> Result<SweetConfig, ServiceError> {
        if let Ok(guard) = self.config_cache.lock()
            && let Some(hit) = guard.get(&locale)
            && hit.fetched_at.elapsed() < Duration::from_secs(CONFIG_TTL_SECS)
        {
            return Ok(hit.config.clone());
        }

        self.config_flight.run(locale, || {
            if let Ok(guard) = self.config_cache.lock()
                && let Some(hit) = guard.get(&locale)
                && hit.fetched_at.elapsed() < Duration::from_secs(CONFIG_TTL_SECS)
            {
                return Ok(hit.config.clone());
            }

            let reply = self
                .client
                .post_json("MovieService/GetConfiguration.json", &json!({}), locale)?;
            let cfg = parse_configuration_reply(&reply)?;

            if let Ok(mut guard) = self.config_cache.lock() {
                guard.insert(
                    locale,
                    ConfigCache {
                        fetched_at: Instant::now(),
                        config: cfg.clone(),
                    },
                );
            }
            Ok(cfg)
        })
    }

    /// Fetches and caches excluded movie genre IDs (`[1, 3]`) per `locale` with singleflight coalescing.
    fn get_excluded_movie_genre_ids(&self, locale: LocaleCode) -> HashSet<i64> {
        if let Ok(guard) = self.excluded_genres_cache.lock()
            && let Some(hit) = guard.get(&locale)
            && hit.fetched_at.elapsed() < Duration::from_secs(CONFIG_TTL_SECS)
        {
            return hit.ids.clone();
        }

        self.excluded_genres_flight
            .run(locale, || {
                if let Ok(guard) = self.excluded_genres_cache.lock()
                    && let Some(hit) = guard.get(&locale)
                    && hit.fetched_at.elapsed() < Duration::from_secs(CONFIG_TTL_SECS)
                {
                    return Ok(hit.ids.clone());
                }
                let mut excluded: HashSet<i64> = HashSet::new();
                for ex_gid in [1, 3] {
                    if let Ok(v) = self.client.post_json(
                        "MovieService/GetGenreMovies.json",
                        &json!({ "genre_id": ex_gid }),
                        locale,
                    ) && let Some(arr) = v.get("movies").and_then(Value::as_array)
                    {
                        for id in arr.iter().filter_map(parse_i64) {
                            excluded.insert(id);
                        }
                    }
                }
                if let Ok(mut guard) = self.excluded_genres_cache.lock() {
                    guard.insert(
                        locale,
                        ExcludedGenresCache {
                            fetched_at: Instant::now(),
                            ids: excluded.clone(),
                        },
                    );
                }
                Ok(excluded)
            })
            .unwrap_or_default()
    }

    /// Fetches `TvService/GetChannels.json` (singleflight-coalesced per `locale` and sanitized),
    /// persists normalized channels/EPG into `SweetStore`, applies 9-tab taxonomy mapping,
    /// 4K UHD gating, and SD-twin deduplication.
    pub fn load_channels(
        &self,
        quality_cap: AbrCap,
        tab_id: &str,
        query: &str,
        locale: LocaleCode,
        now_s: i64,
    ) -> Result<Vec<ChannelSummary>, ServiceError> {
        let reply = self.channels_flight.run(locale, || {
            let raw = self.client.post_json(
                "TvService/GetChannels.json",
                &json!({
                    "epg_limit_prev": 10,
                    "epg_limit_next": 100,
                    "need_categories": true,
                    "need_epg": true,
                    "need_list": true,
                    "need_icons": true,
                    "need_big_icons": true
                }),
                locale,
            )?;
            let clean = sanitize_channels_doc(&raw);
            self.sweet_store
                .upsert_channels_with_locale(&clean, now_s, locale)?;
            Ok(clean)
        })?;

        let mut raw_summaries = self.sweet_store.get_channel_summaries()?;
        enrich_channel_tabs(&reply, &mut raw_summaries);
        if let Some(ref st) = self.state_store
            && let Ok(favs) = st.list_favourites(Some("sweettv"))
        {
            let fav_set: HashSet<String> = favs.into_iter().map(|f| f.fav_key).collect();
            for ch in &mut raw_summaries {
                if fav_set.contains(&format!("ch:{}", ch.id)) {
                    ch.favourite = Some(true);
                }
            }
        }
        Ok(filter_and_deduplicate_channels(
            &raw_summaries,
            quality_cap,
            tab_id,
            query,
        ))
    }

    /// Loads detailed movie/series metadata with `duration > 0` released episode gating,
    /// `/cdn-cgi/image/` HQ artwork recovery, numeric country mapping, and `SweetStore` caching
    /// (never storing `watch_info` or stream URLs).
    pub fn load_vod_detail(
        &self,
        movie_id: &str,
        locale: LocaleCode,
        now_s: i64,
    ) -> Result<VodCatalogItem, ServiceError> {
        self.load_vod_detail_with_cap(movie_id, locale, AbrCap::Unlimited, now_s)
    }

    /// Validate `item_id` format synchronously before dispatching async network work.
    pub fn validate_vod_item_id(item_id: &str) -> Result<(), ServiceError> {
        let trimmed = item_id.trim();
        if let Some(col_raw) = trimmed.strip_prefix("epg:") {
            col_raw.parse::<i64>().map_err(|_| {
                ServiceError::InvalidArgument(format!("invalid epg collection id: {item_id}"))
            })?;
            return Ok(());
        }
        trimmed
            .strip_prefix("vod:")
            .unwrap_or(trimmed)
            .parse::<i64>()
            .map_err(|_| ServiceError::InvalidArgument(format!("invalid movie_id: {item_id}")))?;
        Ok(())
    }

    fn store_vod_detail_cache(&self, key: VodDetailCacheKey, item: &VodCatalogItem, now_s: i64) {
        let seq = self.next_lru_seq();
        if let Ok(mut guard) = self.vod_detail_cache.write() {
            if guard.len() >= MAX_VOD_DETAIL_CACHE_ENTRIES
                && !guard.contains_key(&key)
                && let Some(oldest_k) = guard
                    .iter()
                    .min_by_key(|(_, v)| v.last_used_seq)
                    .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest_k);
            }
            guard.insert(
                key.clone(),
                CachedVodDetail {
                    item: item.clone(),
                    fetched_at_s: now_s,
                    last_used_seq: seq,
                },
            );
        }
        if let Ok(val) = serde_json::to_value(item) {
            let swr_key = swr_key_for_vod_detail(&key);
            let _ = self.sweet_store.put_swr(
                &swr_key,
                &val,
                VOD_DETAIL_FRESH_TTL_SECS as f64,
                now_s as f64,
            );
        }
    }

    /// Look up VOD detail (movie, series, or `epg:` collection) in RAM LRU and `SweetStore` SWR.
    pub fn try_lookup_vod_detail(
        &self,
        item_id: &str,
        locale: LocaleCode,
        quality_cap: AbrCap,
        now_s: i64,
    ) -> VodDetailCacheLookup {
        let key = VodDetailCacheKey {
            item_id: item_id.trim().to_owned(),
            locale,
            quality_cap,
        };
        if let Ok(guard) = self.vod_detail_cache.read()
            && let Some(hit) = guard.get(&key)
        {
            let age = now_s - hit.fetched_at_s;
            if (0..VOD_DETAIL_FRESH_TTL_SECS).contains(&age) {
                return VodDetailCacheLookup::Fresh {
                    item: hit.item.clone(),
                    fetched_at_ms: hit.fetched_at_s * 1000,
                };
            }
            if (VOD_DETAIL_FRESH_TTL_SECS..VOD_DETAIL_SWR_WINDOW_SECS).contains(&age) {
                return VodDetailCacheLookup::Stale {
                    item: hit.item.clone(),
                    fetched_at_ms: hit.fetched_at_s * 1000,
                };
            }
        }
        let swr_key = swr_key_for_vod_detail(&key);
        if let Ok(Some(swr_hit)) = self.sweet_store.get_swr(
            &swr_key,
            VOD_DETAIL_SWR_WINDOW_SECS as f64,
            now_s as f64,
        ) && let Ok(item) = serde_json::from_value::<VodCatalogItem>(swr_hit.data)
        {
            let fetched_at_s = swr_hit.fetched_at as i64;
            let seq = self.next_lru_seq();
            if let Ok(mut guard) = self.vod_detail_cache.write() {
                if guard.len() >= MAX_VOD_DETAIL_CACHE_ENTRIES
                    && !guard.contains_key(&key)
                    && let Some(oldest_k) = guard
                        .iter()
                        .min_by_key(|(_, v)| v.last_used_seq)
                        .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest_k);
                }
                guard.insert(
                    key,
                    CachedVodDetail {
                        item: item.clone(),
                        fetched_at_s,
                        last_used_seq: seq,
                    },
                );
            }
            if swr_hit.stale {
                return VodDetailCacheLookup::Stale {
                    item,
                    fetched_at_ms: fetched_at_s * 1000,
                };
            }
            return VodDetailCacheLookup::Fresh {
                item,
                fetched_at_ms: fetched_at_s * 1000,
            };
        }
        VodDetailCacheLookup::Miss
    }

    /// Loads detailed movie/series/show metadata from cache if fresh/stale, otherwise fetches
    /// upstream via singleflight coalescing.
    pub fn load_vod_detail_with_cap(
        &self,
        item_id: &str,
        locale: LocaleCode,
        quality_cap: AbrCap,
        now_s: i64,
    ) -> Result<VodCatalogItem, ServiceError> {
        Self::validate_vod_item_id(item_id)?;
        match self.try_lookup_vod_detail(item_id, locale, quality_cap, now_s) {
            VodDetailCacheLookup::Fresh { item, .. } | VodDetailCacheLookup::Stale { item, .. } => {
                return Ok(item);
            }
            VodDetailCacheLookup::Miss => {}
        }
        self.refresh_vod_detail_now(item_id, locale, quality_cap, now_s)
    }

    /// Fetches fresh VOD detail (movie/series or `epg:` collection) via singleflight coalescing
    /// and persists to both RAM LRU and `SweetStore`.
    pub fn refresh_vod_detail_now(
        &self,
        item_id: &str,
        locale: LocaleCode,
        quality_cap: AbrCap,
        now_s: i64,
    ) -> Result<VodCatalogItem, ServiceError> {
        Self::validate_vod_item_id(item_id)?;
        let trimmed = item_id.trim();
        let cache_key = VodDetailCacheKey {
            item_id: trimmed.to_owned(),
            locale,
            quality_cap,
        };
        self.vod_detail_flight.run(cache_key.clone(), || {
            if let Some(col_raw) = trimmed.strip_prefix("epg:") {
                let cid: i64 = col_raw.parse().map_err(|_| {
                    ServiceError::InvalidArgument(format!("invalid epg collection id: {item_id}"))
                })?;
                let ci_reply = self.client.post_json(
                    "MovieService/GetCollectionInfo.json",
                    &json!({ "id_list": [cid], "need_translations": true }),
                    locale,
                )?;
                let col = ci_reply
                    .get("collections")
                    .or_else(|| ci_reply.get("collection"))
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter()
                            .find(|c| c.get("id").and_then(parse_i64) == Some(cid))
                            .or_else(|| arr.first())
                    })
                    .ok_or_else(|| ServiceError::NotFound(format!("collection {cid} not found")))?;
                let title = col
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                if title.is_empty() {
                    return Err(ServiceError::NotFound(format!(
                        "collection {cid} has empty title"
                    )));
                }
                let poster_uri = col
                    .get("poster_url")
                    .or_else(|| col.get("horizontal_poster_url"))
                    .and_then(Value::as_str)
                    .map(strip_cloudflare_image_proxy)
                    .unwrap_or_default();
                let banner_uri = resolve_hero_artwork(
                    col.get("banner_url").and_then(Value::as_str),
                    None,
                    col.get("horizontal_poster_url").and_then(Value::as_str),
                    col.get("poster_url").and_then(Value::as_str),
                );
                let item = VodCatalogItem {
                    id: format!("epg:{cid}"),
                    kind: VodKind::ShowTv,
                    title,
                    subtitle: None,
                    description: col
                        .get("description")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    poster_uri,
                    banner_uri: (!banner_uri.is_empty()).then_some(banner_uri),
                    duration_ms: None,
                    year: None,
                    imdb: None,
                    channel_title: None,
                    published_ms: None,
                    view_count: None,
                    is_live: None,
                    episode_count: None,
                    favourite: None,
                    seasons: None,
                    channel_id: None,
                    start_ms: None,
                };
                self.store_vod_detail_cache(cache_key.clone(), &item, now_s);
                return Ok(item);
            }

            let mid_num: i64 = trimmed
                .strip_prefix("vod:")
                .unwrap_or(trimmed)
                .parse()
                .map_err(|_| {
                    ServiceError::InvalidArgument(format!("invalid movie_id: {item_id}"))
                })?;

            let reply = self.client.post_json(
                "MovieService/GetMovieInfo.json",
                &json!({ "movies": [mid_num], "need_extended_info": true }),
                locale,
            )?;
            let movies = reply
                .get("movies")
                .and_then(Value::as_array)
                .ok_or_else(|| ServiceError::Service("missing movies array".to_owned()))?;
            let movie = movies
                .iter()
                .find(|m| m.get("id").and_then(parse_i64) == Some(mid_num))
                .or_else(|| movies.first())
                .ok_or_else(|| ServiceError::NotFound(format!("movie {mid_num} not found")))?;

            if !is_movie_available(movie) {
                return Err(ServiceError::NotFound(format!(
                    "movie {mid_num} is unavailable"
                )));
            }
            if quality_cap != AbrCap::Unlimited && is_uhd_movie(movie) {
                return Err(ServiceError::NotFound(format!(
                    "movie {mid_num} requires unlimited quality cap"
                )));
            }

            let cfg = self.get_configuration(locale).ok();
            let item = movie_to_catalog_item(movie, cfg.as_ref());

            // Persist sanitized title detail (never watch_info or GetLink)
            let detail_doc = build_sanitized_title_detail_for_store(movie, &item, cfg.as_ref());
            self.sweet_store.upsert_title_detail(&detail_doc, now_s)?;
            self.store_vod_detail_cache(cache_key.clone(), &item, now_s);

            Ok(item)
        })
    }

    /// Strictly uncached `TvService/OpenStream.json` resolution for live or archive TV.
    pub fn open_tv_stream(&self, channel_id: i64, epg_id: Option<i64>, exclude_hosts: &[&str], locale: LocaleCode) -> Result<tvos_player::ResolvedStream, ServiceError> {
        let mut body = json!({ "channel_id": channel_id, "accept_scheme": ["HTTP_HLS", "HTTP_DASH"], "multistream": true });
        if let Some(eid) = epg_id.filter(|&id| id > 0) && let Some(obj) = body.as_object_mut() {
            obj.insert("epg_id".to_owned(), json!(eid));
        }
        let reply = self.client.post_json("TvService/OpenStream.json", &body, locale)?;
        tvos_player::parse_stream_link_response(&reply, exclude_hosts, &["sweet.tv"]).map_err(|e| ServiceError::Service(e.message))
    }

    /// Strictly uncached `MovieService/GetLink.json` resolution with mirror host failover.
    pub fn resolve_vod_stream(&self, movie_id: i64, episode_id: Option<i64>, owner_id: i64, quality_cap: AbrCap, exclude_hosts: &[&str], locale: LocaleCode) -> Result<tvos_player::ResolvedStream, ServiceError> {
        let mut body = json!({
            "movie_id": movie_id, "owner_id": owner_id, "video_quality_id": video_quality_id(quality_cap),
            "audio_track": -1, "preferred_link_type": 0, "subtitle": "all"
        });
        if let Some(ep_id) = episode_id.filter(|&id| id > 0) && let Some(obj) = body.as_object_mut() {
            obj.insert("episode_id".to_owned(), json!(ep_id));
        }
        let reply = self.client.post_json("MovieService/GetLink.json", &body, locale)?;
        tvos_player::parse_stream_link_response(&reply, exclude_hosts, &["sweet.tv"]).map_err(|e| ServiceError::Service(e.message))
    }

    /// Strictly uncached `MovieService/GetLink.json` resolution; never saved to `SweetStore`.
    pub fn resolve_vod_link(
        &self,
        movie_id: i64,
        episode_id: Option<i64>,
        owner_id: i64,
        quality_cap: AbrCap,
        locale: LocaleCode,
    ) -> Result<ResolvedVodLink, ServiceError> {
        let mut body = json!({
            "movie_id": movie_id,
            "owner_id": owner_id,
            "video_quality_id": video_quality_id(quality_cap),
            "audio_track": -1,
            "preferred_link_type": 0,
            "subtitle": "all"
        });
        if let Some(ep_id) = episode_id
            && ep_id > 0
            && let Some(obj) = body.as_object_mut()
        {
            obj.insert("episode_id".to_owned(), json!(ep_id));
        }
        let reply = self
            .client
            .post_json("MovieService/GetLink.json", &body, locale)?;
        parse_get_link_json(&reply)
    }

    pub fn load_day_epg(
        &self,
        channel_id: &str,
        moment_s: i64,
        locale: LocaleCode,
        now_s: i64,
    ) -> Result<Vec<EpgProgram>, ServiceError> {
        let cid_num: i64 = channel_id
            .trim()
            .parse()
            .map_err(|_| ServiceError::InvalidArgument(format!("invalid channel_id: {channel_id}")))?;
        let day_key = day_key_from_ts(moment_s);
        let flight_key = (channel_id.trim().to_owned(), day_key.clone(), locale);

        self.epg_day_flight.run(flight_key, || {
            let reply = self.client.post_json(
                "TvService/GetChannels.json",
                &json!({
                    "channels": [cid_num],
                    "epg_current_time": moment_s,
                    "epg_limit_prev": 30,
                    "epg_limit_next": 30,
                    "need_epg": true,
                    "need_list": true,
                    "need_categories": false
                }),
                locale,
            )?;
            let mut records = Vec::new();
            if let Some(list) = reply.get("list").and_then(Value::as_array) {
                for ch in list {
                    if ch.get("id").and_then(parse_i64) == Some(cid_num)
                        && let Some(epg) = ch.get("epg").and_then(Value::as_array)
                    {
                        records.extend(epg.iter().cloned());
                    }
                }
            }
            self.sweet_store
                .upsert_epg_with_locale(channel_id, &records, now_s, "day", locale)?;
            let _ = self
                .sweet_store
                .record_epg_day_fetched(channel_id, &day_key, now_s);

            let stored = self.sweet_store.channel_day(channel_id, &day_key, now_s)?;
            let programs = stored
                .into_iter()
                .filter_map(|v| {
                    let id = v.get("id")?.as_str()?.to_owned();
                    let cid = v.get("cid")?.as_str()?.to_owned();
                    let raw_title = v.get("title")?.as_str()?;
                    let title = strip_programme_prefix(raw_title, locale);
                    let start_s = v.get("time_start")?.as_i64()?;
                    let stop_s = v.get("time_stop")?.as_i64()?;
                    let poster_uri = v
                        .get("image_url")
                        .or_else(|| v.get("preview"))
                        .and_then(Value::as_str)
                        .map(strip_cloudflare_image_proxy)
                        .filter(|s| !s.is_empty());
                    let can_archive = v.get("can_archive").and_then(Value::as_bool);
                    let subtitle = v
                        .get("description")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    Some(EpgProgram {
                        id,
                        channel_id: cid,
                        title,
                        subtitle,
                        start_ms: start_s * 1000,
                        end_ms: stop_s * 1000,
                        poster_uri,
                        can_archive,
                    })
                })
                .collect();
            Ok(programs)
        })
    }
}

impl<C: SweetHttpClient + 'static> SweetTvService<C> {
    fn refresh_item_favourites(&self, section: &str, mut ev: CoreEvent) -> CoreEvent {
        if matches!(section, "channels" | "movies" | "series" | "shows")
            && let Some(ref st) = self.state_store
            && let Ok(favs) = st.list_favourites(Some("sweettv"))
            && let CoreEvent::CatalogSlice { ref mut items, .. } = ev
        {
            let fav_set: HashSet<String> = favs.into_iter().map(|f| f.fav_key).collect();
            for item in items {
                let is_fav = if section == "channels" {
                    fav_set.contains(&format!("ch:{}", item.id)) || fav_set.contains(&item.id)
                } else {
                    fav_set.contains(&format!("vod:{}", item.id)) || fav_set.contains(&item.id)
                };
                item.favourite = if is_fav { Some(true) } else { None };
            }
        }
        ev
    }

    fn store_cached_section(&self, key: SectionCacheKey, event: &CoreEvent, now_s: i64) {
        let seq = self.next_lru_seq();
        if key.section == "search" {
            // Search is RAM-only (max 32 LRU entries), never persisted to SQLite
            if let Ok(mut guard) = self.search_cache.write() {
                if guard.len() >= MAX_SEARCH_CACHE_ENTRIES
                    && !guard.contains_key(&key)
                    && let Some(oldest_k) = guard
                        .iter()
                        .min_by_key(|(_, v)| v.last_used_seq)
                        .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest_k);
                }
                guard.insert(
                    key,
                    CachedSectionPayload {
                        event: event.clone(),
                        fetched_at_s: now_s,
                        last_used_seq: seq,
                    },
                );
            }
            return;
        }

        let (fresh_ttl_s, _) = section_ttls(&key.section);
        if let Ok(mut guard) = self.section_cache.write() {
            guard.insert(
                key.clone(),
                CachedSectionPayload {
                    event: event.clone(),
                    fetched_at_s: now_s,
                    last_used_seq: seq,
                },
            );
        }
        if let Ok(val) = serde_json::to_value(event) {
            let swr_key = swr_key_for_section(&key);
            let _ = self
                .sweet_store
                .put_swr(&swr_key, &val, fresh_ttl_s as f64, now_s as f64);
        }
    }

    /// Look up a catalog slice in RAM LRU and `SweetStore` SWR, distinguishing `Fresh`, `Stale`, and `Miss`.
    #[allow(clippy::too_many_arguments)]
    pub fn try_lookup_cached_catalog(
        &self,
        section: &str,
        filter: Option<&str>,
        sort: Option<&str>,
        query: Option<&str>,
        offset: usize,
        limit: usize,
        quality_cap: AbrCap,
        locale: LocaleCode,
        now_s: i64,
    ) -> CatalogCacheLookup {
        let effective_limit = limit.clamp(1, 50);
        let query_empty = query.map(str::trim).unwrap_or("").is_empty();
        let is_search = section == "search";
        let is_main_section = matches!(section, "channels" | "movies" | "series" | "shows");
        if (!is_main_section && !is_search) || (is_main_section && !query_empty) {
            return CatalogCacheLookup::Miss;
        }

        let (fresh_ttl_s, swr_window_s) = section_ttls(section);
        let key = build_section_cache_key(
            section,
            filter,
            sort,
            query,
            offset,
            effective_limit,
            quality_cap,
            locale,
        );

        if is_search {
            if let Ok(guard) = self.search_cache.read()
                && let Some(hit) = guard.get(&key)
            {
                let age = now_s - hit.fetched_at_s;
                if (0..fresh_ttl_s).contains(&age) {
                    let ev = stamp_catalog_event(
                        hit.event.clone(),
                        filter,
                        sort,
                        query,
                        false,
                        false,
                        hit.fetched_at_s * 1000,
                    );
                    return CatalogCacheLookup::Fresh(ev);
                }
                if (fresh_ttl_s..swr_window_s).contains(&age) {
                    let ev = stamp_catalog_event(
                        hit.event.clone(),
                        filter,
                        sort,
                        query,
                        true,
                        true,
                        hit.fetched_at_s * 1000,
                    );
                    return CatalogCacheLookup::Stale { event: ev };
                }
            }
            return CatalogCacheLookup::Miss;
        }

        let canonical_key =
            if offset + effective_limit <= 50 && (offset != 0 || effective_limit != 50) {
                Some(build_section_cache_key(
                    section, filter, sort, None, 0, 50, quality_cap, locale,
                ))
            } else {
                None
            };

        if let Ok(guard) = self.section_cache.read() {
            if let Some(hit) = guard.get(&key) {
                let age = now_s - hit.fetched_at_s;
                if (0..fresh_ttl_s).contains(&age) {
                    let ev = self.refresh_item_favourites(
                        section,
                        stamp_catalog_event(
                            hit.event.clone(),
                            filter,
                            sort,
                            query,
                            false,
                            false,
                            hit.fetched_at_s * 1000,
                        ),
                    );
                    return CatalogCacheLookup::Fresh(ev);
                }
                if (fresh_ttl_s..swr_window_s).contains(&age) {
                    let ev = self.refresh_item_favourites(
                        section,
                        stamp_catalog_event(
                            hit.event.clone(),
                            filter,
                            sort,
                            query,
                            true,
                            true,
                            hit.fetched_at_s * 1000,
                        ),
                    );
                    return CatalogCacheLookup::Stale { event: ev };
                }
            }
            if let Some(ref ckey) = canonical_key
                && let Some(hit) = guard.get(ckey)
            {
                let age = now_s - hit.fetched_at_s;
                if (0..swr_window_s).contains(&age)
                    && let Some(sliced) = slice_catalog_event(&hit.event, offset, effective_limit)
                {
                    let is_stale = age >= fresh_ttl_s;
                    let ev = self.refresh_item_favourites(
                        section,
                        stamp_catalog_event(
                            sliced,
                            filter,
                            sort,
                            query,
                            is_stale,
                            is_stale,
                            hit.fetched_at_s * 1000,
                        ),
                    );
                    return if is_stale {
                        CatalogCacheLookup::Stale { event: ev }
                    } else {
                        CatalogCacheLookup::Fresh(ev)
                    };
                }
            }
        }

        // Fall back to SweetStore SQLite SWR cache and promote into RAM on hit
        let swr_key = swr_key_for_section(&key);
        if let Ok(Some(swr_hit)) =
            self.sweet_store
                .get_swr(&swr_key, swr_window_s as f64, now_s as f64)
            && let Ok(ev) = serde_json::from_value::<CoreEvent>(swr_hit.data)
        {
            let fetched_at_s = swr_hit.fetched_at as i64;
            let seq = self.next_lru_seq();
            if let Ok(mut guard) = self.section_cache.write() {
                guard.insert(
                    key,
                    CachedSectionPayload {
                        event: ev.clone(),
                        fetched_at_s,
                        last_used_seq: seq,
                    },
                );
            }
            let age = now_s - fetched_at_s;
            let is_stale = swr_hit.stale || age >= fresh_ttl_s;
            let stamped = self.refresh_item_favourites(
                section,
                stamp_catalog_event(
                    ev,
                    filter,
                    sort,
                    query,
                    is_stale,
                    is_stale,
                    fetched_at_s * 1000,
                ),
            );
            return if is_stale {
                CatalogCacheLookup::Stale { event: stamped }
            } else {
                CatalogCacheLookup::Fresh(stamped)
            };
        }

        CatalogCacheLookup::Miss
    }

    #[allow(clippy::too_many_arguments)]
    pub fn try_get_cached_catalog(
        &self,
        section: &str,
        filter: Option<&str>,
        sort: Option<&str>,
        query: Option<&str>,
        offset: usize,
        limit: usize,
        quality_cap: AbrCap,
        locale: LocaleCode,
        now_s: i64,
    ) -> Option<CoreEvent> {
        match self.try_lookup_cached_catalog(
            section,
            filter,
            sort,
            query,
            offset,
            limit,
            quality_cap,
            locale,
            now_s,
        ) {
            CatalogCacheLookup::Fresh(ev) | CatalogCacheLookup::Stale { event: ev } => Some(ev),
            CatalogCacheLookup::Miss => None,
        }
    }

    /// Fetch fresh catalog data through the singleflight coalescer and store in cache.
    #[allow(clippy::too_many_arguments)]
    pub fn refresh_catalog_now(
        &self,
        section: &str,
        filter: Option<&str>,
        sort: Option<&str>,
        query: Option<&str>,
        offset: usize,
        limit: usize,
        quality_cap: AbrCap,
        locale: LocaleCode,
        now_s: i64,
    ) -> Result<CoreEvent, ServiceError> {
        let effective_limit = limit.clamp(1, 50);
        let query_empty = query.map(str::trim).unwrap_or("").is_empty();
        let is_cacheable = section == "search"
            || (query_empty && matches!(section, "channels" | "movies" | "series" | "shows"));

        if !is_cacheable {
            let fresh = self.load_catalog_uncached(
                section,
                filter,
                sort,
                query,
                offset,
                effective_limit,
                quality_cap,
                locale,
                now_s,
            )?;
            return Ok(self.refresh_item_favourites(
                section,
                stamp_catalog_event(fresh, filter, sort, query, false, false, now_s * 1000),
            ));
        }

        let key = build_section_cache_key(
            section,
            filter,
            sort,
            query,
            offset,
            effective_limit,
            quality_cap,
            locale,
        );
        self.catalog_flight.run(key.clone(), || {
            let fresh = self.load_catalog_uncached(
                section,
                filter,
                sort,
                query,
                offset,
                effective_limit,
                quality_cap,
                locale,
                now_s,
            )?;
            let stamped =
                stamp_catalog_event(fresh, filter, sort, query, false, false, now_s * 1000);
            self.store_cached_section(key.clone(), &stamped, now_s);
            Ok(self.refresh_item_favourites(section, stamped))
        })
    }

fn enqueue_bounded_bg_job(job: Box<dyn FnOnce() + Send + 'static>) {
    static BG_TX: OnceLock<std::sync::mpsc::Sender<Box<dyn FnOnce() + Send + 'static>>> =
        OnceLock::new();
    let tx = BG_TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send + 'static>>();
        let rx = Arc::new(Mutex::new(rx));
        for idx in 0..2 {
            let rx_clone = Arc::clone(&rx);
            let _ = std::thread::Builder::new()
                .name(format!("sweettv-swr-bg-{idx}"))
                .spawn(move || {
                    loop {
                        let next = rx_clone.lock().ok().and_then(|g| g.recv().ok());
                        let Some(task) = next else {
                            break;
                        };
                        task();
                    }
                });
        }
        tx
    });
    let _ = tx.send(job);
}

    #[allow(clippy::too_many_arguments)]
    pub fn load_catalog(
        &self,
        section: &str,
        filter: Option<&str>,
        sort: Option<&str>,
        query: Option<&str>,
        offset: usize,
        limit: usize,
        quality_cap: AbrCap,
        locale: LocaleCode,
        now_s: i64,
    ) -> Result<CoreEvent, ServiceError> {
        match self.try_lookup_cached_catalog(
            section,
            filter,
            sort,
            query,
            offset,
            limit,
            quality_cap,
            locale,
            now_s,
        ) {
            CatalogCacheLookup::Fresh(ev) => Ok(ev),
            CatalogCacheLookup::Stale { event: ev } => {
                // Trigger bounded background revalidation for direct sync callers.
                let svc = Self {
                    client: Arc::clone(&self.client),
                    sweet_store: Arc::clone(&self.sweet_store),
                    state_store: self.state_store.clone(),
                    config_cache: Arc::clone(&self.config_cache),
                    config_flight: Arc::clone(&self.config_flight),
                    excluded_genres_cache: Arc::clone(&self.excluded_genres_cache),
                    excluded_genres_flight: Arc::clone(&self.excluded_genres_flight),
                    channels_flight: Arc::clone(&self.channels_flight),
                    epg_day_flight: Arc::clone(&self.epg_day_flight),
                    section_cache: Arc::clone(&self.section_cache),
                    search_cache: Arc::clone(&self.search_cache),
                    catalog_flight: Arc::clone(&self.catalog_flight),
                    vod_detail_cache: Arc::clone(&self.vod_detail_cache),
                    vod_detail_flight: Arc::clone(&self.vod_detail_flight),
                    lru_seq: Arc::clone(&self.lru_seq),
                };
                let sec = section.to_owned();
                let f_opt = filter.map(str::to_owned);
                let s_opt = sort.map(str::to_owned);
                let q_opt = query.map(str::to_owned);
                Self::enqueue_bounded_bg_job(Box::new(move || {
                    let _ = svc.refresh_catalog_now(
                        &sec,
                        f_opt.as_deref(),
                        s_opt.as_deref(),
                        q_opt.as_deref(),
                        offset,
                        limit,
                        quality_cap,
                        locale,
                        now_s,
                    );
                }));
                Ok(ev)
            }
            CatalogCacheLookup::Miss => self.refresh_catalog_now(
                section,
                filter,
                sort,
                query,
                offset,
                limit,
                quality_cap,
                locale,
                now_s,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn load_catalog_uncached(
        &self,
        section: &str,
        filter: Option<&str>,
        sort: Option<&str>,
        query: Option<&str>,
        offset: usize,
        effective_limit: usize,
        quality_cap: AbrCap,
        locale: LocaleCode,
        now_s: i64,
    ) -> Result<CoreEvent, ServiceError> {
        let cfg = match section {
            "movies" | "series" | "shows" => Some(self.get_configuration(locale)?),
            _ => self.get_configuration(locale).ok(),
        };
        let mut item_genres: HashMap<String, Vec<i64>> = HashMap::new();
        let mut known_total_override: Option<usize> = None;

        let mut items: Vec<VodCatalogItem> = match section {
            "channels" => {
                let tab = filter.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("all");
                let channels = self.load_channels(
                    quality_cap,
                    tab,
                    query.unwrap_or(""),
                    locale,
                    now_s,
                )?;
                channels
                    .into_iter()
                    .map(|ch| VodCatalogItem {
                        id: ch.id,
                        kind: VodKind::ShowTv,
                        title: ch.title,
                        subtitle: Some(ch.number.to_string()),
                        description: None,
                        poster_uri: ch.logo_uri,
                        banner_uri: None,
                        duration_ms: None,
                        year: None,
                        imdb: None,
                        channel_title: None,
                        published_ms: None,
                        view_count: None,
                        is_live: Some(true),
                        episode_count: None,
                        favourite: ch.favourite,
                        seasons: None,
                        channel_id: None,
                        start_ms: None,
                    })
                    .collect()
            }
            "movies" | "series" => {
                let requested_genre_id = filter
                    .map(str::trim)
                    .filter(|s| !is_all_filter_for_section(section, s))
                    .and_then(parse_genre_filter_id);
                let default_genre_id = if section == "series" { 1 } else { 61 };
                let mut used_direct_genre = false;
                let mut ids: Vec<i64> = if section == "movies"
                    && let Some(fgid) = requested_genre_id
                    && fgid > 0
                    && fgid != 61
                {
                    match self.client.post_json(
                        "MovieService/GetGenreMovies.json",
                        &json!({ "genre_id": fgid }),
                        locale,
                    ) {
                        Ok(reply) => {
                            let direct: Vec<i64> = reply
                                .get("movies")
                                .and_then(Value::as_array)
                                .map(|a| {
                                    a.iter()
                                        .filter_map(parse_i64)
                                        .filter(|&id| id > 0)
                                        .collect()
                                })
                                .unwrap_or_default();
                            if !direct.is_empty() {
                                used_direct_genre = true;
                                direct
                            } else {
                                Vec::new()
                            }
                        }
                        Err(_) => Vec::new(),
                    }
                } else {
                    Vec::new()
                };

                if !used_direct_genre {
                    let ids_reply = self.client.post_json(
                        "MovieService/GetGenreMovies.json",
                        &json!({ "genre_id": default_genre_id }),
                        locale,
                    )?;
                    ids = ids_reply
                        .get("movies")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(parse_i64)
                                .filter(|&id| id > 0)
                                .collect()
                        })
                        .unwrap_or_default();
                }

                if section == "series" {
                    let mut seen_ids: HashSet<i64> = ids.iter().copied().collect();
                    if let Ok(col_reply) = self.client.post_json(
                        "MovieService/GetCollections.json",
                        &json!({ "type": 3 }),
                        locale,
                    ) {
                        for col in col_reply
                            .get("collection")
                            .or_else(|| col_reply.get("collections"))
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                        {
                            let is_movie_col = matches!(
                                col.get("type").and_then(Value::as_str),
                                Some("Movie") | Some("") | None
                            );
                            if !is_movie_col {
                                continue;
                            }
                            if let Some(arr) = col.get("id_list").and_then(Value::as_array) {
                                for id in arr.iter().filter_map(parse_i64).filter(|&id| id > 0) {
                                    if seen_ids.insert(id) {
                                        ids.push(id);
                                    }
                                }
                            }
                        }
                    }
                } else {
                    let excluded = self.get_excluded_movie_genre_ids(locale);
                    ids.retain(|id| !excluded.contains(id));
                }

                if ids.is_empty() {
                    Vec::new()
                } else {
                    let sort_id = parse_sort_id(sort);
                    let has_query = query.map(str::trim).is_some_and(|s| !s.is_empty());
                    let has_client_filter = !used_direct_genre
                        && filter
                            .map(str::trim)
                            .is_some_and(|s| !is_all_filter_for_section(section, s));
                    let needs_scan = has_client_filter || has_query;
                    let target_count = if needs_scan {
                        usize::MAX
                    } else {
                        offset.saturating_add(effective_limit)
                    };
                    let max_chunks = if needs_scan {
                        MAX_FILTER_SCAN_CHUNKS
                    } else {
                        (target_count / MOVIE_INFO_CHUNK_SIZE).saturating_add(2)
                    };

                    let mut out = Vec::new();
                    let mut processed_ids: HashSet<i64> = HashSet::new();
                    let mut consumed_candidates = 0usize;

                    for (chunk_idx, chunk) in ids.chunks(MOVIE_INFO_CHUNK_SIZE).enumerate() {
                        if chunk_idx >= max_chunks || out.len() >= target_count {
                            break;
                        }
                        consumed_candidates += chunk.len();
                        let info_reply = self.client.post_json(
                            "MovieService/GetMovieInfo.json",
                            &json!({
                                "movies": chunk,
                                "limit": chunk.len(),
                                "offset": 0,
                                "sort_mode_id": sort_id,
                                "need_extended_info": false
                            }),
                            locale,
                        )?;
                        let chunk_set: HashSet<i64> = chunk.iter().copied().collect();
                        for m in info_reply
                            .get("movies")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                        {
                            let Some(mid) = m.get("id").and_then(parse_i64) else {
                                continue;
                            };
                            if !chunk_set.contains(&mid) || !processed_ids.insert(mid) {
                                continue;
                            }
                            if !is_movie_available(m) {
                                continue;
                            }
                            if quality_cap != AbrCap::Unlimited && is_uhd_movie(m) {
                                continue;
                            }
                            let item = movie_to_catalog_item_internal(
                                m,
                                cfg.as_ref(),
                                section == "series",
                            );
                            if section == "movies" && item.kind == VodKind::Series {
                                continue;
                            }
                            let gids: Vec<i64> = m
                                .get("genres")
                                .and_then(Value::as_array)
                                .map(|a| a.iter().filter_map(parse_i64).collect())
                                .unwrap_or_default();
                            item_genres.insert(item.id.clone(), gids);
                            out.push(item);
                        }
                    }
                    if !needs_scan && consumed_candidates < ids.len() {
                        known_total_override =
                            Some(out.len().saturating_add(ids.len() - consumed_candidates));
                    }
                    out
                }
            }
            "shows" => {
                let col_reply = self.client.post_json(
                    "MovieService/GetCollections.json",
                    &json!({ "type": 7 }),
                    locale,
                )?;
                let mut movie_ids = Vec::new();
                let mut seen_movie_ids = HashSet::new();
                let mut epg_col_ids = Vec::new();
                let mut seen_epg_cols = HashSet::new();
                for col in col_reply
                    .get("collection")
                    .or_else(|| col_reply.get("collections"))
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    match col.get("type").and_then(Value::as_str) {
                        Some("Movie") => {
                            if let Some(arr) = col.get("id_list").and_then(Value::as_array) {
                                for id in arr.iter().filter_map(parse_i64).filter(|&id| id > 0) {
                                    if seen_movie_ids.insert(id) {
                                        movie_ids.push(id);
                                    }
                                }
                            }
                        }
                        Some("Epg") => {
                            if let Some(cid) = col.get("id").and_then(parse_i64)
                                && cid > 0
                                && seen_epg_cols.insert(cid)
                            {
                                epg_col_ids.push(cid);
                            }
                        }
                        _ => {}
                    }
                }

                let mut out = Vec::new();
                let target_shows = if filter.is_some_and(|f| !f.is_empty() && f != "all") {
                    (offset + effective_limit).max(100)
                } else {
                    (offset + effective_limit).max(50)
                };
                for chunk in movie_ids.chunks(MOVIE_INFO_CHUNK_SIZE) {
                    if out.len() >= target_shows {
                        break;
                    }
                    let m_reply = self.client.post_json(
                        "MovieService/GetMovieInfo.json",
                        &json!({
                            "movies": chunk,
                            "limit": chunk.len(),
                            "offset": 0,
                            "need_extended_info": false
                        }),
                        locale,
                    )?;
                    let chunk_set: HashSet<i64> = chunk.iter().copied().collect();
                    for m in m_reply
                        .get("movies")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let Some(mid) = m.get("id").and_then(parse_i64) else {
                            continue;
                        };
                        if !chunk_set.contains(&mid) {
                            continue;
                        }
                        if is_movie_available(m)
                            && (quality_cap == AbrCap::Unlimited || !is_uhd_movie(m))
                        {
                            let mut card =
                                movie_to_catalog_item_internal(m, cfg.as_ref(), false);
                            card.kind = VodKind::ShowVod;
                            let gids: Vec<i64> = m
                                .get("genres")
                                .and_then(Value::as_array)
                                .map(|a| a.iter().filter_map(parse_i64).collect())
                                .unwrap_or_default();
                            item_genres.insert(card.id.clone(), gids);
                            out.push(card);
                        }
                    }
                }

                for chunk in epg_col_ids.chunks(MOVIE_INFO_CHUNK_SIZE).take(1) {
                    let ci_reply = self.client.post_json(
                        "MovieService/GetCollectionInfo.json",
                        &json!({ "id_list": chunk, "need_translations": true }),
                        locale,
                    )?;
                    for col in ci_reply
                        .get("collections")
                        .or_else(|| ci_reply.get("collection"))
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let Some(cid) = col.get("id").and_then(parse_i64) else {
                            continue;
                        };
                        let title = col
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_owned();
                        if title.is_empty() {
                            continue;
                        }
                        let poster_uri = col
                            .get("poster_url")
                            .or_else(|| col.get("horizontal_poster_url"))
                            .and_then(Value::as_str)
                            .map(strip_cloudflare_image_proxy)
                            .unwrap_or_default();
                        let banner_uri = resolve_hero_artwork(
                            col.get("banner_url").and_then(Value::as_str),
                            None,
                            col.get("horizontal_poster_url").and_then(Value::as_str),
                            col.get("poster_url").and_then(Value::as_str),
                        );
                        out.push(VodCatalogItem {
                            id: format!("epg:{cid}"),
                            kind: VodKind::ShowTv,
                            title,
                            subtitle: None,
                            description: col
                                .get("description")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            poster_uri,
                            banner_uri: (!banner_uri.is_empty()).then_some(banner_uri),
                            duration_ms: None,
                            year: None,
                            imdb: None,
                            channel_title: None,
                            published_ms: None,
                            view_count: None,
                            is_live: None,
                            episode_count: None,
                            favourite: None,
                            seasons: None,
                            channel_id: None,
                            start_ms: None,
                        });
                    }
                }
                out
            }
            "search" => {
                let needle = query.unwrap_or("").trim();
                let reply = if needle.len() >= 2 {
                    self.client.post_json(
                        "SearchService/Search.json",
                        &json!({ "needle": needle }),
                        locale,
                    )?
                } else {
                    self.client
                        .post_json("SearchService/GetTop.json", &json!({}), locale)?
                };
                parse_search_items(&reply, quality_cap)
            }
            "favourites" => {
                if let Some(ref st) = self.state_store {
                    let favs = st.list_favourites(Some("sweettv"))?;
                    favs.into_iter()
                        .map(|f| VodCatalogItem {
                            id: f.fav_key,
                            kind: VodKind::Movie,
                            title: f.title,
                            subtitle: None,
                            description: None,
                            poster_uri: strip_cloudflare_image_proxy(&f.thumb),
                            banner_uri: None,
                            duration_ms: None,
                            year: None,
                            imdb: None,
                            channel_title: None,
                            published_ms: None,
                            view_count: None,
                            is_live: None,
                            episode_count: None,
                            favourite: Some(true),
                            seasons: None,
                            channel_id: None,
                            start_ms: None,
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            }
            "continue" => {
                if let Some(ref st) = self.state_store {
                    let recs = st.list_resume(Some("sweettv"), Some(20))?;
                    recs.into_iter()
                        .filter(|r| !r.done && r.pos_ms > 0)
                        .map(|r| {
                            let title = r
                                .meta
                                .get("title")
                                .and_then(Value::as_str)
                                .unwrap_or(&r.media_key)
                                .to_owned();
                            let thumb = r
                                .meta
                                .get("thumb")
                                .and_then(Value::as_str)
                                .map(strip_cloudflare_image_proxy)
                                .unwrap_or_default();
                            VodCatalogItem {
                                id: r.media_key,
                                kind: VodKind::Movie,
                                title,
                                subtitle: None,
                                description: None,
                                poster_uri: thumb,
                                banner_uri: None,
                                duration_ms: (r.total_ms > 0).then_some(r.total_ms),
                                year: None,
                                imdb: None,
                                channel_title: None,
                                published_ms: None,
                                view_count: None,
                                is_live: None,
                                episode_count: None,
                                favourite: None,
                                seasons: None,
                                channel_id: None,
                                start_ms: None,
                            }
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };

        if let Some(f) = filter
            .map(str::trim)
            .filter(|s| !is_all_filter_for_section(section, s))
            && section != "channels"
        {
            if section == "shows" && f.eq_ignore_ascii_case("special") {
                items.retain(|it| it.kind == VodKind::ShowVod);
            } else if section == "shows" && f.eq_ignore_ascii_case("tv") {
                items.retain(|it| it.kind == VodKind::ShowTv);
            } else if section == "search" && f.eq_ignore_ascii_case("shows") {
                items.retain(|it| {
                    matches!(
                        it.kind,
                        VodKind::ShowTv | VodKind::ShowVod | VodKind::Series
                    )
                });
            } else if section == "search" && f.eq_ignore_ascii_case("movies") {
                items.retain(|it| it.kind == VodKind::Movie);
            } else if section == "search" && f.eq_ignore_ascii_case("channels") {
                items.retain(|it| it.kind == VodKind::ShowTv);
            } else if let Some(gid) = parse_genre_filter_id(f) {
                items.retain(|it| {
                    item_genres
                        .get(&it.id)
                        .is_some_and(|gids| gids.contains(&gid))
                });
            } else {
                let fl = f.to_lowercase();
                let matching_gids: Vec<i64> = cfg
                    .as_ref()
                    .map(|c| {
                        c.genres
                            .iter()
                            .filter(|g| g.label.to_lowercase().contains(&fl))
                            .filter_map(|g| g.id.parse::<i64>().ok())
                            .collect()
                    })
                    .unwrap_or_default();
                items.retain(|it| {
                    (!matching_gids.is_empty()
                        && item_genres
                            .get(&it.id)
                            .is_some_and(|gids| gids.iter().any(|g| matching_gids.contains(g))))
                        || it
                            .subtitle
                            .as_deref()
                            .is_some_and(|s| s.to_lowercase().contains(&fl))
                        || it.title.to_lowercase().contains(&fl)
                });
            }
        }

        if let Some(q) = query.map(str::trim).filter(|s| !s.is_empty())
            && section != "channels"
        {
            let ql = q.to_lowercase();
            items.retain(|it| {
                it.title.to_lowercase().contains(&ql)
                    || it
                        .subtitle
                        .as_deref()
                        .is_some_and(|s| s.to_lowercase().contains(&ql))
            });
        }

        let item_count = items.len();
        let total = known_total_override.unwrap_or(item_count);
        let start = offset.min(item_count);
        let end = start.saturating_add(effective_limit).min(item_count);
        let slice = items[start..end].to_vec();

        Ok(CoreEvent::CatalogSlice {
            source: SourceApp::Sweettv,
            section: section.to_owned(),
            folder_id: None,
            items: slice,
            total,
            offset: start,
            genres: cfg.as_ref().map(|c| c.genres.clone()),
            sort_modes: cfg.as_ref().map(|c| c.sort_modes.clone()),
            categories: Some(sweettv_channel_tabs(locale)),
            request_id: None,
            filter: filter
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            sort: sort
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            query: query
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            stale: Some(false),
            revalidating: Some(false),
            fetched_at_ms: Some(now_s * 1000),
        })
    }
}

fn parse_genre_filter_id(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    let num_str = trimmed
        .strip_prefix("g:")
        .or_else(|| trimmed.strip_prefix("G:"))
        .unwrap_or(trimmed);
    num_str.parse::<i64>().ok()
}

fn parse_id_string(val: Option<&Value>) -> Option<String> {
    val.and_then(parse_i64)
        .filter(|&n| n > 0)
        .map(|n| n.to_string())
}

fn parse_i64(val: &Value) -> Option<i64> {
    match val {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn upgrade_https(raw: &str) -> Option<String> {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("http://") {
        Some(format!("https://{rest}"))
    } else if t.starts_with("https://") {
        Some(t.to_owned())
    } else {
        None
    }
}

fn cfg_label(obj: &serde_json::Map<String, Value>) -> Option<String> {
    let title = obj
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    title.or(name).map(str::to_owned)
}

pub fn parse_configuration_reply(reply: &Value) -> Result<SweetConfig, ServiceError> {
    let mut genres = Vec::new();
    for g in reply
        .get("genres")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(obj) = g.as_object()
            && let Some(id) = obj.get("id").and_then(parse_i64)
            && let Some(label) = cfg_label(obj)
        {
            genres.push(CatalogMetaOption {
                id: id.to_string(),
                label,
            });
        }
    }

    let mut modes_by_id = HashMap::new();
    for m in reply
        .get("sort_modes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(obj) = m.as_object()
            && let Some(id) = obj.get("id").and_then(parse_i64)
            && SORT_MODE_IDS.contains(&id)
            && let Some(label) = cfg_label(obj)
        {
            modes_by_id.insert(id, label);
        }
    }
    let sort_modes = SORT_MODE_IDS
        .iter()
        .filter_map(|id| {
            modes_by_id.get(id).map(|label| CatalogMetaOption {
                id: id.to_string(),
                label: label.clone(),
            })
        })
        .collect();

    let mut countries = BTreeMap::new();
    for co in reply
        .get("countries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(obj) = co.as_object()
            && let Some(id) = obj.get("id").and_then(parse_i64)
            && let Some(label) = cfg_label(obj)
        {
            countries.insert(id, label);
        }
    }

    Ok(SweetConfig {
        genres,
        sort_modes,
        countries,
    })
}

fn enrich_channel_tabs(reply: &Value, summaries: &mut [ChannelSummary]) {
    let mut cat_caption_by_id = HashMap::new();
    if let Some(cats) = reply.get("categories").and_then(Value::as_array) {
        for c in cats {
            if let Some(id) = c.get("id").and_then(parse_i64)
                && let Some(cap) = c
                    .get("caption")
                    .or_else(|| c.get("name"))
                    .and_then(Value::as_str)
            {
                cat_caption_by_id.insert(id, cap.to_lowercase());
            }
        }
    }

    let mut fast_by_cid = HashSet::new();
    if let Some(list) = reply.get("list").and_then(Value::as_array) {
        for ch in list {
            if ch.get("is_fast_channel").and_then(Value::as_bool) == Some(true)
                && let Some(id) = ch.get("id").and_then(parse_i64)
            {
                fast_by_cid.insert(id.to_string());
            }
        }
    }

    for ch in summaries {
        ch.logo_uri = strip_cloudflare_image_proxy(&ch.logo_uri);
        let mut tabs = Vec::new();
        if let Some(ref raw_cats) = ch.categories {
            for rc in raw_cats {
                tabs.push(rc.clone());
                if let Ok(cid_num) = rc.parse::<i64>() {
                    if let Some(cap) = cat_caption_by_id.get(&cid_num) {
                        if let Some(tab) = map_category_caption_to_tab(cap) {
                            tabs.push(tab.to_owned());
                        }
                    } else if cid_num == 1 {
                        tabs.push("main".to_owned());
                    }
                }
            }
        }
        if fast_by_cid.contains(&ch.id) {
            tabs.push("fast".to_owned());
        }
        tabs.sort();
        tabs.dedup();
        if !tabs.is_empty() {
            ch.categories = Some(tabs);
        }
    }
}

fn map_category_caption_to_tab(cap: &str) -> Option<&'static str> {
    if cap.contains("основ") || cap.contains("main") || cap.contains("нац") {
        Some("main")
    } else if cap.contains("кино") || cap.contains("кіно") || cap.contains("сериал") || cap.contains("cinema") {
        Some("g:cinema")
    } else if cap.contains("познав") || cap.contains("пізнав") || cap.contains("knowledge") {
        Some("g:knowledge")
    } else if cap.contains("дет") || cap.contains("дит") || cap.contains("kids") {
        Some("g:kids")
    } else if cap.contains("спорт") || cap.contains("sport") {
        Some("g:sport")
    } else if cap.contains("новост") || cap.contains("новин") || cap.contains("news") {
        Some("g:news")
    } else if cap.contains("муз") || cap.contains("music") {
        Some("g:music")
    } else if cap.contains("24/7") || cap.contains("fast") {
        Some("fast")
    } else {
        None
    }
}

fn is_movie_available(m: &Value) -> bool {
    if m.get("availability_info")
        .and_then(|a| a.get("available"))
        .and_then(Value::as_bool)
        == Some(false)
    {
        return false;
    }
    m.get("available").and_then(Value::as_bool) != Some(false)
}

fn is_uhd_movie(m: &Value) -> bool {
    match m.get("genres") {
        Some(Value::Array(arr)) => arr.iter().filter_map(parse_i64).any(|g| g == UHD_GENRE_ID),
        Some(Value::String(s)) => s.to_ascii_lowercase().contains("ultra hd"),
        _ => false,
    }
}

fn parse_sort_id(sort: Option<&str>) -> i64 {
    match sort.unwrap_or("popular").trim().to_ascii_lowercase().as_str() {
        "newest" | "2" => 2,
        "imdb" | "3" => 3,
        "alpha" | "5" => 5,
        "6" => 6,
        _ => 1,
    }
}

fn movie_to_catalog_item(m: &Value, cfg: Option<&SweetConfig>) -> VodCatalogItem {
    movie_to_catalog_item_internal(m, cfg, false)
}

fn movie_to_catalog_item_internal(
    m: &Value,
    cfg: Option<&SweetConfig>,
    force_series: bool,
) -> VodCatalogItem {
    let id = m
        .get("id")
        .and_then(parse_i64)
        .map(|n| n.to_string())
        .unwrap_or_default();
    let title = m
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let poster_uri = m
        .get("poster_url")
        .or_else(|| m.get("original_poster_url"))
        .or_else(|| m.get("horizontal_poster_url"))
        .and_then(Value::as_str)
        .map(strip_cloudflare_image_proxy)
        .unwrap_or_default();
    let banner = resolve_hero_artwork(
        m.get("banner_url").and_then(Value::as_str),
        m.get("original_banner_url").and_then(Value::as_str),
        m.get("horizontal_poster_url").and_then(Value::as_str),
        m.get("poster_url").and_then(Value::as_str),
    );
    let dur_s = m.get("duration").and_then(parse_i64).unwrap_or(0);
    let year = m
        .get("year")
        .and_then(parse_i64)
        .filter(|&y| y > 0)
        .map(|y| y as u16);
    let imdb = m.get("rating_imdb").and_then(Value::as_f64);

    let mut seasons_out = Vec::new();
    if let Some(seasons) = m.get("seasons").and_then(Value::as_array) {
        for (idx, s) in seasons.iter().enumerate() {
            let s_num = s
                .get("number")
                .and_then(parse_i64)
                .filter(|&n| n > 0)
                .unwrap_or((idx + 1) as i64) as u32;
            let s_title = s
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Season {s_num}"));
            let episodes = s
                .get("episodes")
                .and_then(Value::as_array)
                .map(|eps| filter_released_episodes(eps))
                .unwrap_or_default();
            seasons_out.push(VodSeason {
                number: s_num,
                title: s_title,
                episodes,
            });
        }
    }

    let genre_ids: Vec<i64> = m
        .get("genres")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(parse_i64).collect())
        .unwrap_or_default();
    let is_serial = m.get("is_serial").and_then(Value::as_bool) == Some(true);
    let seasons_count_pos = m
        .get("seasons_count")
        .and_then(parse_i64)
        .is_some_and(|c| c > 0);
    let is_series =
        force_series || !seasons_out.is_empty() || genre_ids.contains(&1) || is_serial || seasons_count_pos;

    let subtitle = cfg.and_then(|c| {
        let gnames: Vec<String> = genre_ids
            .iter()
            .filter_map(|gid| c.genres.iter().find(|g| g.id == gid.to_string()))
            .map(|g| g.label.clone())
            .collect();
        let cnames: Vec<String> = m
            .get("countries")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|cv| {
                if let Some(cid) = parse_i64(cv) {
                    c.countries.get(&cid).cloned()
                } else {
                    cv.as_str().map(str::to_owned)
                }
            })
            .collect();
        let mut parts = Vec::new();
        if !gnames.is_empty() {
            parts.push(gnames.join(", "));
        }
        if !cnames.is_empty() {
            parts.push(cnames.join(", "));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    });

    VodCatalogItem {
        id,
        kind: if is_series {
            VodKind::Series
        } else {
            VodKind::Movie
        },
        title,
        subtitle,
        description: m
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_owned),
        poster_uri,
        banner_uri: (!banner.is_empty()).then_some(banner),
        duration_ms: (dur_s > 0).then_some(dur_s.saturating_mul(1000)),
        year,
        imdb,
        channel_title: None,
        published_ms: None,
        view_count: None,
        is_live: None,
        episode_count: None,
        favourite: None,
        seasons: (!seasons_out.is_empty()).then_some(seasons_out),
        channel_id: None,
        start_ms: None,
    }
}

fn build_sanitized_title_detail_for_store(
    raw_movie: &Value,
    item: &VodCatalogItem,
    cfg: Option<&SweetConfig>,
) -> Value {
    let genres: Vec<i64> = raw_movie
        .get("genres")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(parse_i64).collect())
        .unwrap_or_default();
    let countries: Vec<String> = raw_movie
        .get("countries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|cv| {
            if let Some(cid) = parse_i64(cv) {
                cfg.and_then(|c| c.countries.get(&cid).cloned())
            } else {
                cv.as_str().map(str::to_owned)
            }
        })
        .collect();
    let seasons_val: Vec<Value> = item
        .seasons
        .as_ref()
        .map(|ss| {
            ss.iter()
                .map(|s| {
                    let eps: Vec<Value> = s
                        .episodes
                        .iter()
                        .map(|ep| {
                            json!({
                                "id": ep.id.parse::<i64>().unwrap_or(0),
                                "number": ep.number,
                                "title": ep.title,
                                "duration": ep.duration_ms / 1000,
                                "coming_soon": ep.coming_soon == Some(true),
                            })
                        })
                        .collect();
                    json!({
                        "number": s.number,
                        "title": s.title,
                        "episodes": eps
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    json!({
        "ok": true,
        "id": format!("vod:{}", item.id),
        "kind": if item.kind == VodKind::Series { "series" } else { "movie" },
        "title": item.title,
        "description": item.description.clone().unwrap_or_default(),
        "poster": item.poster_uri,
        "banner": item.banner_uri.clone().unwrap_or_default(),
        "year": item.year.unwrap_or(0),
        "duration": item.duration_ms.unwrap_or(0) / 1000,
        "imdb": item.imdb.unwrap_or(0.0),
        "genres": genres,
        "countries": countries,
        "seasons": seasons_val
    })
}

fn parse_search_items(reply: &Value, quality_cap: AbrCap) -> Vec<VodCatalogItem> {
    let mut out = Vec::new();
    for item in reply
        .get("result")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let kind_str = item.get("type").and_then(Value::as_str).unwrap_or("");
        let id = item
            .get("id")
            .and_then(parse_i64)
            .map(|n| n.to_string())
            .unwrap_or_default();
        let title = item
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if id.is_empty() || title.is_empty() {
            continue;
        }
        if quality_cap != AbrCap::Unlimited && is_uhd_movie(item) {
            continue;
        }
        let kind = match kind_str {
            "Channel" | "EpgRecord" => VodKind::ShowTv,
            "Movie" => {
                if !is_movie_available(item) {
                    continue;
                }
                let genres: Vec<i64> = item
                    .get("genres")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(parse_i64).collect())
                    .unwrap_or_default();
                let seasons_count_pos = item
                    .get("seasons_count")
                    .and_then(parse_i64)
                    .is_some_and(|c| c > 0);
                if item.get("is_serial").and_then(Value::as_bool) == Some(true)
                    || genres.contains(&1)
                    || seasons_count_pos
                {
                    VodKind::Series
                } else {
                    VodKind::Movie
                }
            }
            _ => continue,
        };
        let (channel_id, start_ms) = if kind_str == "EpgRecord" {
            let cid = parse_id_string(item.get("sub_id"));
            let sms = item
                .get("time_start")
                .and_then(parse_i64)
                .filter(|&s| s > 0)
                .map(|s| if s > 100_000_000_000 { s } else { s * 1000 });
            (cid, sms)
        } else {
            (None, None)
        };
        let poster_uri = item
            .get("image_url")
            .and_then(Value::as_str)
            .map(strip_cloudflare_image_proxy)
            .unwrap_or_default();
        out.push(VodCatalogItem {
            id,
            kind,
            title,
            subtitle: item
                .get("subtext")
                .and_then(Value::as_str)
                .map(str::to_owned),
            description: None,
            poster_uri,
            banner_uri: None,
            duration_ms: None,
            year: item
                .get("year")
                .and_then(parse_i64)
                .filter(|&y| y > 0)
                .map(|y| y as u16),
            imdb: None,
            channel_title: None,
            published_ms: None,
            view_count: None,
            is_live: None,
            episode_count: None,
            favourite: None,
            seasons: None,
            channel_id,
            start_ms,
        });
    }
    out
}

impl<C: SweetHttpClient + 'static> tvos_player::playback_core::StreamResolver for SweetTvService<C> {
    fn resolve_channel_stream(&self, channel_id: &str, program_id: Option<&str>, exclude_hosts: &[String]) -> Result<tvos_player::ResolvedStream, tvos_protocol::PlayerControlError> {
        let cid: i64 = channel_id.trim().strip_prefix("ch:").unwrap_or(channel_id.trim()).parse().map_err(|_| tvos_protocol::PlayerControlError {
            code: tvos_protocol::CommandErrorCode::InvalidCommand,
            message: format!("invalid SWEET.TV channel_id: {channel_id}"),
        })?;
        let epg_id = program_id.map(str::trim).and_then(|s| s.parse::<i64>().ok()).filter(|&id| id > 0);
        let excludes: Vec<&str> = exclude_hosts.iter().map(String::as_str).collect();
        self.open_tv_stream(cid, epg_id, &excludes, LocaleCode::Ru).map_err(|e| tvos_protocol::PlayerControlError {
            code: tvos_protocol::CommandErrorCode::StreamUnavailable,
            message: e.to_string(),
        })
    }

    fn resolve_vod_stream(&self, content_id: &str, episode_id: Option<&str>, quality_cap: AbrCap, exclude_hosts: &[String]) -> Result<tvos_player::ResolvedStream, tvos_protocol::PlayerControlError> {
        let mid: i64 = content_id.trim().strip_prefix("vod:").unwrap_or(content_id.trim()).parse().map_err(|_| tvos_protocol::PlayerControlError {
            code: tvos_protocol::CommandErrorCode::InvalidCommand,
            message: format!("invalid SWEET.TV content_id: {content_id}"),
        })?;
        let ep_id = episode_id.map(str::trim).and_then(|s| s.parse::<i64>().ok()).filter(|&id| id > 0);
        let excludes: Vec<&str> = exclude_hosts.iter().map(String::as_str).collect();
        self.resolve_vod_stream(mid, ep_id, 0, quality_cap, &excludes, LocaleCode::Ru).map_err(|e| tvos_protocol::PlayerControlError {
            code: tvos_protocol::CommandErrorCode::StreamUnavailable,
            message: e.to_string(),
        })
    }
}

/// Deterministic `SweetHttpClient` backed by recorded JSON fixtures matching `docs/sweettv-api.md`.
pub struct MockSweetClient {
    fixtures: Mutex<HashMap<String, Result<Value, SweetClientError>>>,
    calls: Mutex<Vec<(String, Value, LocaleCode)>>,
}

impl MockSweetClient {
    pub fn new() -> Self {
        Self {
            fixtures: Mutex::new(HashMap::new()),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn with_default_fixtures() -> Self {
        let client = Self::new();
        let doc: Value = serde_json::from_str(include_str!(
            "../fixtures/responses.json"
        ))
        .expect("valid sweettv fixtures JSON");
        if let Some(map) = doc.as_object() {
            for (key, val) in map {
                client.insert_reply(key.clone(), val.clone());
            }
        }
        client
    }

    pub fn insert_reply(&self, key: impl Into<String>, reply: Value) {
        if let Ok(mut guard) = self.fixtures.lock() {
            guard.insert(key.into(), Ok(reply));
        }
    }

    pub fn insert_error(&self, key: impl Into<String>, err: SweetClientError) {
        if let Ok(mut guard) = self.fixtures.lock() {
            guard.insert(key.into(), Err(err));
        }
    }

    pub fn recorded_calls(&self) -> Vec<(String, Value, LocaleCode)> {
        self.calls.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl Default for MockSweetClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SweetHttpClient for MockSweetClient {
    fn post_json(
        &self,
        method: &str,
        body: &Value,
        lang: LocaleCode,
    ) -> Result<Value, SweetClientError> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push((method.to_owned(), body.clone(), lang));
        }
        let guard = self
            .fixtures
            .lock()
            .map_err(|_| SweetClientError::Network("mock lock poisoned".to_owned()))?;

        if method == "MovieService/GetGenreMovies.json"
            && let Some(gid) = body.get("genre_id").and_then(parse_i64)
        {
            let scoped = format!("{method}:{gid}");
            if let Some(res) = guard.get(&scoped) {
                return res.clone();
            }
        }
        if method == "MovieService/GetCollections.json"
            && let Some(t) = body.get("type").and_then(parse_i64)
        {
            let scoped = format!("{method}:{t}");
            if let Some(res) = guard.get(&scoped) {
                return res.clone();
            }
        }
        if let Some(res) = guard.get(method) {
            return res.clone();
        }
        Err(SweetClientError::Service(format!(
            "no fixture registered for {method}"
        )))
    }
}

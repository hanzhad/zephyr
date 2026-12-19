use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tvos_protocol::{
    CatalogMetaOption, CoreEvent, LocaleCode, SearchKind, SourceApp, VodCatalogItem, VodKind,
    YtHasChannel,
};

use crate::error::ServiceError;
use crate::live_client::{parse_data_api_v3_response, parse_innertube_response};

const MAX_ENTRIES_PER_PAGE: usize = 200;
const MAX_AUTO_PAGES: usize = 8;
pub const YT_FRESH_TTL_SECS: i64 = 300;
pub const YT_SWR_WINDOW_SECS: i64 = 1800;
pub const YT_SEARCH_FRESH_TTL_SECS: i64 = 120;
pub const YT_SEARCH_SWR_WINDOW_SECS: i64 = 300;
const MAX_YT_CACHE_ENTRIES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum YouTubeClientError {
    #[error("network error: {0}")]
    Network(String),
    #[error("authentication required or rejected: {0}")]
    Auth(String),
    #[error("youtube api error {code}: {message}")]
    Api { code: i64, message: String },
    #[error("invalid response: {0}")]
    Format(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum YouTubeApiRequest {
    Browse {
        browse_id: String,
        params: Option<String>,
        page_token: Option<String>,
    },
    Search {
        query: String,
        search_kind: SearchKind,
        order: Option<String>,
        page_token: Option<String>,
    },
    PlaylistItems {
        playlist_id: String,
        page_token: Option<String>,
    },
    VideoDetails {
        video_ids: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct YouTubePageResponse {
    #[serde(default)]
    pub items: Vec<VodCatalogItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

pub trait YouTubeApiClient: Send + Sync {
    fn execute(
        &self,
        req: &YouTubeApiRequest,
        account: &YouTubeAccountContext,
    ) -> Result<YouTubePageResponse, YouTubeClientError>;
}

impl<T: YouTubeApiClient + ?Sized> YouTubeApiClient for Arc<T> {
    fn execute(
        &self,
        req: &YouTubeApiRequest,
        account: &YouTubeAccountContext,
    ) -> Result<YouTubePageResponse, YouTubeClientError> {
        (**self).execute(req, account)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YouTubeSection {
    Recommendations,
    Subscriptions,
    WatchLater,
    History,
    Playlists,
    Trending,
    Search,
}

impl YouTubeSection {
    pub const ALL: [Self; 7] = [
        Self::Recommendations,
        Self::Subscriptions,
        Self::WatchLater,
        Self::History,
        Self::Playlists,
        Self::Trending,
        Self::Search,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Recommendations => "recommendations",
            Self::Subscriptions => "subscriptions",
            Self::WatchLater => "watch_later",
            Self::History => "history",
            Self::Playlists => "playlists",
            Self::Trending => "trending",
            Self::Search => "search",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "recommendations" | "rec" => Some(Self::Recommendations),
            "subscriptions" | "subs" => Some(Self::Subscriptions),
            "watch_later" | "later" => Some(Self::WatchLater),
            "history" => Some(Self::History),
            "playlists" | "lists" => Some(Self::Playlists),
            "trending" | "trend" => Some(Self::Trending),
            "search" => Some(Self::Search),
            _ => None,
        }
    }

    pub const fn needs_login(self) -> bool {
        matches!(
            self,
            Self::Recommendations
                | Self::Subscriptions
                | Self::WatchLater
                | Self::History
                | Self::Playlists
        )
    }

    pub const fn needs_channel(self) -> bool {
        matches!(self, Self::Subscriptions | Self::WatchLater | Self::Playlists)
    }

    pub fn default_request(self) -> Option<YouTubeApiRequest> {
        match self {
            Self::Recommendations => Some(YouTubeApiRequest::Browse {
                browse_id: "FEwhat_to_watch".to_owned(),
                params: None,
                page_token: None,
            }),
            Self::Subscriptions => Some(YouTubeApiRequest::Browse {
                browse_id: "FEsubscriptions".to_owned(),
                params: None,
                page_token: None,
            }),
            Self::WatchLater => Some(YouTubeApiRequest::PlaylistItems {
                playlist_id: "WL".to_owned(),
                page_token: None,
            }),
            Self::History => Some(YouTubeApiRequest::Browse {
                browse_id: "FEhistory".to_owned(),
                params: None,
                page_token: None,
            }),
            Self::Playlists => Some(YouTubeApiRequest::Browse {
                browse_id: "FElibrary".to_owned(),
                params: None,
                page_token: None,
            }),
            Self::Trending => Some(YouTubeApiRequest::Browse {
                browse_id: "FEtrending".to_owned(),
                params: None,
                page_token: None,
            }),
            Self::Search => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YouTubeStateCard {
    None,
    NeedKey,
    SignIn,
    NoChannel,
    Empty,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateCardMessage {
    pub title: String,
    pub text: String,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YouTubeAccountContext {
    pub keys_configured: bool,
    pub signed_in: bool,
    pub has_channel: YtHasChannel,
}

impl Default for YouTubeAccountContext {
    fn default() -> Self {
        Self {
            keys_configured: true,
            signed_in: true,
            has_channel: YtHasChannel::Yes,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct YouTubeCatalogResponse {
    pub event: CoreEvent,
    pub state_card: YouTubeStateCard,
    pub message: Option<StateCardMessage>,
    pub has_more: bool,
    pub discovered_routes: BTreeMap<String, String>,
}

pub fn youtube_search_chips(locale: LocaleCode) -> Vec<CatalogMetaOption> {
    let labels = match locale {
        LocaleCode::Ru => ["Все", "Видео", "Плейлисты", "Каналы", "Эфир"],
        LocaleCode::Uk => ["Усі", "Відео", "Плейлисти", "Канали", "Ефір"],
        LocaleCode::En => ["All", "Video", "Playlists", "Channels", "Live"],
    };
    let ids = ["all", "video", "playlist", "channel", "live"];
    ids.iter()
        .zip(labels.iter())
        .map(|(&id, &label)| CatalogMetaOption {
            id: id.to_owned(),
            label: label.to_owned(),
        })
        .collect()
}

pub fn build_youtube_search_request(
    query: &str,
    search_kind: SearchKind,
    order: Option<&str>,
    page_token: Option<&str>,
) -> YouTubeApiRequest {
    let cleaned: String = clean_youtube_text(query).chars().take(80).collect();
    let cleaned_order = order
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty());
    let cleaned_token = page_token
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    YouTubeApiRequest::Search {
        query: cleaned,
        search_kind,
        order: cleaned_order,
        page_token: cleaned_token,
    }
}

pub fn clean_youtube_text(raw: &str) -> String {
    let stripped = strip_html_tags(raw);
    let unescaped = decode_basic_html_entities(&stripped);
    let filtered: String = unescaped
        .chars()
        .filter(|&c| !is_unrenderable(c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    filtered.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(lt_idx) = rest.find('<') {
        out.push_str(&rest[..lt_idx]);
        let after_lt = &rest[lt_idx + 1..];
        if let Some(gt_idx) = after_lt.find('>') {
            let tag_inner = &after_lt[..gt_idx];
            let valid_tag = !tag_inner.is_empty()
                && !tag_inner.contains('<')
                && tag_inner
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '/');
            if valid_tag {
                let tag_name = tag_inner
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("");
                if matches!(
                    tag_name.to_ascii_lowercase().as_str(),
                    "br" | "p" | "div" | "li"
                ) {
                    out.push(' ');
                }
                rest = &after_lt[gt_idx + 1..];
                continue;
            }
        }
        out.push('<');
        rest = after_lt;
    }
    out.push_str(rest);
    out
}

fn decode_basic_html_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

fn is_unrenderable(c: char) -> bool {
    let code = c as u32;
    if code > 0xFFFF {
        return !(0x1D400..=0x1D7FF).contains(&code);
    }
    matches!(
        code,
        0x2190..=0x2BFF
            | 0xFE00..=0xFE0F
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x20E3
            | 0x3030
            | 0x303D
            | 0x3297
            | 0x3299
            | 0xD800..=0xDFFF
            | 0xFFF0..=0xFFFF
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct YouTubeCacheKey {
    section: YouTubeSection,
    folder_id: String,
    search_kind: Option<SearchKind>,
    filter: String,
    query: String,
    offset: usize,
    limit: usize,
    locale: LocaleCode,
    signed_in: bool,
    keys_configured: bool,
}

#[derive(Debug, Clone)]
struct CachedYouTubeEntry {
    response: YouTubeCatalogResponse,
    fetched_at_s: i64,
    last_used_seq: u64,
}

#[derive(Debug, Clone)]
pub enum YouTubeCacheLookup {
    Fresh(YouTubeCatalogResponse),
    Stale(YouTubeCatalogResponse),
    Miss,
}

struct YtFlightSlot<V> {
    result: Mutex<Option<Result<V, String>>>,
    cv: Condvar,
}

struct YtFlightGuard<K: Eq + Hash + Clone, V: Clone> {
    inflight: Arc<Mutex<HashMap<K, Arc<YtFlightSlot<V>>>>>,
    key: K,
    slot: Arc<YtFlightSlot<V>>,
    completed: bool,
}

impl<K: Eq + Hash + Clone, V: Clone> Drop for YtFlightGuard<K, V> {
    fn drop(&mut self) {
        if let Ok(mut map) = self.inflight.lock() {
            map.remove(&self.key);
        }
        if !self.completed {
            if let Ok(mut res) = self.slot.result.lock()
                && res.is_none()
            {
                *res = Some(Err("inflight youtube request aborted".to_owned()));
            }
            self.slot.cv.notify_all();
        }
    }
}

struct YtSingleFlight<K: Eq + Hash + Clone, V: Clone> {
    inflight: Arc<Mutex<HashMap<K, Arc<YtFlightSlot<V>>>>>,
}

impl<K: Eq + Hash + Clone, V: Clone> Default for YtSingleFlight<K, V> {
    fn default() -> Self {
        Self {
            inflight: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl<K: Eq + Hash + Clone, V: Clone> YtSingleFlight<K, V> {
    fn run<F>(&self, key: K, work: F) -> Result<V, ServiceError>
    where
        F: FnOnce() -> Result<V, ServiceError>,
    {
        let (slot, is_leader) = {
            let mut map = self.inflight.lock().expect("yt singleflight lock");
            if let Some(existing) = map.get(&key) {
                (Arc::clone(existing), false)
            } else {
                let s = Arc::new(YtFlightSlot {
                    result: Mutex::new(None),
                    cv: Condvar::new(),
                });
                map.insert(key.clone(), Arc::clone(&s));
                (s, true)
            }
        };

        if !is_leader {
            let mut guard = slot.result.lock().expect("yt singleflight slot lock");
            while guard.is_none() {
                guard = slot.cv.wait(guard).expect("yt singleflight cv wait");
            }
            return match guard.as_ref().expect("result set") {
                Ok(v) => Ok(v.clone()),
                Err(msg) => Err(ServiceError::Service(msg.clone())),
            };
        }

        let mut guard = YtFlightGuard {
            inflight: Arc::clone(&self.inflight),
            key,
            slot: Arc::clone(&slot),
            completed: false,
        };
        let outcome = work();
        {
            let mut res = slot.result.lock().expect("yt singleflight slot lock");
            *res = Some(match &outcome {
                Ok(v) => Ok(v.clone()),
                Err(e) => Err(e.to_string()),
            });
        }
        guard.completed = true;
        drop(guard);
        slot.cv.notify_all();
        outcome
    }
}

fn yt_section_ttls(section: YouTubeSection) -> (i64, i64) {
    if section == YouTubeSection::Search {
        (YT_SEARCH_FRESH_TTL_SECS, YT_SEARCH_SWR_WINDOW_SECS)
    } else {
        (YT_FRESH_TTL_SECS, YT_SWR_WINDOW_SECS)
    }
}

fn current_unix_s() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn stamp_yt_event(
    mut resp: YouTubeCatalogResponse,
    filter: Option<&str>,
    query: Option<&str>,
    stale: bool,
    revalidating: bool,
    fetched_at_ms: i64,
) -> YouTubeCatalogResponse {
    if let CoreEvent::CatalogSlice {
        filter: ref mut ev_filter,
        query: ref mut ev_query,
        stale: ref mut ev_stale,
        revalidating: ref mut ev_reval,
        fetched_at_ms: ref mut ev_fetched,
        ..
    } = resp.event
    {
        *ev_filter = filter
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
    resp
}

pub struct YouTubeService<C: YouTubeApiClient> {
    client: C,
    cache: Arc<RwLock<HashMap<YouTubeCacheKey, CachedYouTubeEntry>>>,
    flight: Arc<YtSingleFlight<YouTubeCacheKey, YouTubeCatalogResponse>>,
    lru_seq: Arc<AtomicU64>,
}

impl<C: YouTubeApiClient> YouTubeService<C> {
    pub fn new(client: C) -> Self {
        Self {
            client,
            cache: Arc::new(RwLock::new(HashMap::new())),
            flight: Arc::new(YtSingleFlight::default()),
            lru_seq: Arc::new(AtomicU64::new(1)),
        }
    }

    pub fn client(&self) -> &C {
        &self.client
    }

    pub fn cached_entry_count(&self) -> usize {
        self.cache.read().map(|g| g.len()).unwrap_or(0)
    }

    /// Clear all cached YouTube slices (e.g. on profile switch, locale switch, or sign-in/out).
    pub fn invalidate_all(&self) {
        if let Ok(mut guard) = self.cache.write() {
            guard.clear();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_cache_key(
        section: YouTubeSection,
        folder_id: Option<&str>,
        search_kind: Option<SearchKind>,
        filter: Option<&str>,
        query: Option<&str>,
        offset: usize,
        effective_limit: usize,
        locale: LocaleCode,
        account: &YouTubeAccountContext,
    ) -> YouTubeCacheKey {
        YouTubeCacheKey {
            section,
            folder_id: folder_id.map(str::trim).unwrap_or("").to_owned(),
            search_kind,
            filter: filter.map(str::trim).unwrap_or("").to_ascii_lowercase(),
            query: query.map(str::trim).unwrap_or("").to_lowercase(),
            offset,
            limit: effective_limit,
            locale,
            signed_in: account.signed_in,
            keys_configured: account.keys_configured,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn try_lookup_cached_catalog(
        &self,
        section_raw: &str,
        folder_id: Option<&str>,
        search_kind: Option<SearchKind>,
        filter: Option<&str>,
        query: Option<&str>,
        offset: usize,
        limit: usize,
        locale: LocaleCode,
        account: &YouTubeAccountContext,
        now_s: i64,
    ) -> YouTubeCacheLookup {
        let section = YouTubeSection::parse(section_raw).unwrap_or(YouTubeSection::Recommendations);
        let effective_limit = limit.clamp(1, 50);
        let key = Self::build_cache_key(
            section,
            folder_id,
            search_kind,
            filter,
            query,
            offset,
            effective_limit,
            locale,
            account,
        );
        let (fresh_ttl_s, swr_window_s) = yt_section_ttls(section);
        if let Ok(guard) = self.cache.read()
            && let Some(hit) = guard.get(&key)
        {
            let age = now_s - hit.fetched_at_s;
            if (0..fresh_ttl_s).contains(&age) {
                return YouTubeCacheLookup::Fresh(stamp_yt_event(
                    hit.response.clone(),
                    filter,
                    query,
                    false,
                    false,
                    hit.fetched_at_s * 1000,
                ));
            }
            if (fresh_ttl_s..swr_window_s).contains(&age) {
                return YouTubeCacheLookup::Stale(stamp_yt_event(
                    hit.response.clone(),
                    filter,
                    query,
                    true,
                    true,
                    hit.fetched_at_s * 1000,
                ));
            }
        }
        YouTubeCacheLookup::Miss
    }

    #[allow(clippy::too_many_arguments)]
    pub fn refresh_catalog_now(
        &self,
        section_raw: &str,
        folder_id: Option<&str>,
        search_kind: Option<SearchKind>,
        filter: Option<&str>,
        query: Option<&str>,
        offset: usize,
        limit: usize,
        locale: LocaleCode,
        account: &YouTubeAccountContext,
        now_s: i64,
    ) -> Result<YouTubeCatalogResponse, ServiceError> {
        let section = YouTubeSection::parse(section_raw).unwrap_or(YouTubeSection::Recommendations);
        let effective_limit = limit.clamp(1, 50);
        let key = Self::build_cache_key(
            section,
            folder_id,
            search_kind,
            filter,
            query,
            offset,
            effective_limit,
            locale,
            account,
        );
        self.flight.run(key.clone(), || {
            let resp = self.load_catalog_uncached(
                section_raw,
                folder_id,
                search_kind,
                filter,
                query,
                offset,
                effective_limit,
                locale,
                account,
                now_s,
            )?;
            if resp.state_card == YouTubeStateCard::None {
                let seq = self.lru_seq.fetch_add(1, Ordering::Relaxed);
                if let Ok(mut guard) = self.cache.write() {
                    if guard.len() >= MAX_YT_CACHE_ENTRIES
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
                        CachedYouTubeEntry {
                            response: resp.clone(),
                            fetched_at_s: now_s,
                            last_used_seq: seq,
                        },
                    );
                }
            }
            Ok(resp)
        })
    }

    pub fn default_section_targets(&self) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        for sec in YouTubeSection::ALL {
            if let Some(req) = sec.default_request() {
                map.insert(sec.as_str().to_owned(), MockYouTubeClient::request_key(&req));
            }
        }
        map
    }

    pub fn load_video_details(
        &self,
        video_ids: &[String],
        account: &YouTubeAccountContext,
    ) -> Result<Vec<VodCatalogItem>, ServiceError> {
        if video_ids.is_empty() {
            return Ok(Vec::new());
        }
        let req = YouTubeApiRequest::VideoDetails {
            video_ids: video_ids.to_vec(),
        };
        let resp = self
            .client
            .execute(&req, account)
            .map_err(|e| ServiceError::Service(e.to_string()))?;
        Ok(resp.items)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn load_catalog(
        &self,
        section_raw: &str,
        folder_id: Option<&str>,
        search_kind: Option<SearchKind>,
        filter: Option<&str>,
        query: Option<&str>,
        offset: usize,
        limit: usize,
        locale: LocaleCode,
        account: &YouTubeAccountContext,
    ) -> Result<YouTubeCatalogResponse, ServiceError> {
        self.load_catalog_at(
            section_raw,
            folder_id,
            search_kind,
            filter,
            query,
            offset,
            limit,
            locale,
            account,
            current_unix_s(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn load_catalog_at(
        &self,
        section_raw: &str,
        folder_id: Option<&str>,
        search_kind: Option<SearchKind>,
        filter: Option<&str>,
        query: Option<&str>,
        offset: usize,
        limit: usize,
        locale: LocaleCode,
        account: &YouTubeAccountContext,
        now_s: i64,
    ) -> Result<YouTubeCatalogResponse, ServiceError> {
        match self.try_lookup_cached_catalog(
            section_raw,
            folder_id,
            search_kind,
            filter,
            query,
            offset,
            limit,
            locale,
            account,
            now_s,
        ) {
            YouTubeCacheLookup::Fresh(resp) | YouTubeCacheLookup::Stale(resp) => Ok(resp),
            YouTubeCacheLookup::Miss => self.refresh_catalog_now(
                section_raw,
                folder_id,
                search_kind,
                filter,
                query,
                offset,
                limit,
                locale,
                account,
                now_s,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn load_catalog_uncached(
        &self,
        section_raw: &str,
        folder_id: Option<&str>,
        search_kind: Option<SearchKind>,
        filter: Option<&str>,
        query: Option<&str>,
        offset: usize,
        limit: usize,
        locale: LocaleCode,
        account: &YouTubeAccountContext,
        now_s: i64,
    ) -> Result<YouTubeCatalogResponse, ServiceError> {
        let section = YouTubeSection::parse(section_raw).unwrap_or(YouTubeSection::Recommendations);
        let effective_limit = limit.clamp(1, 50);
        let targets = self.default_section_targets();

        if folder_id.is_none() && section.needs_login() && !account.signed_in {
            let card = if !account.keys_configured {
                YouTubeStateCard::NeedKey
            } else {
                YouTubeStateCard::SignIn
            };
            return Ok(self.empty_response(section, None, card, locale, targets, None));
        }

        let initial_request = if let Some(fid) = folder_id.filter(|s| !s.trim().is_empty()) {
            normalize_folder_request(fid)
        } else if section == YouTubeSection::Search {
            let kind = search_kind
                .or_else(|| filter.and_then(parse_search_kind_str))
                .unwrap_or(SearchKind::Video);
            let q = query.unwrap_or("").trim();
            if q.is_empty() {
                return Ok(self.empty_response(
                    section,
                    None,
                    YouTubeStateCard::Empty,
                    locale,
                    targets,
                    Some("Type a query to search YouTube.".to_owned()),
                ));
            }
            let req = build_youtube_search_request(q, kind, None, None);
            if let YouTubeApiRequest::Search { ref query, .. } = req
                && query.is_empty()
            {
                return Ok(self.empty_response(
                    section,
                    None,
                    YouTubeStateCard::Empty,
                    locale,
                    targets,
                    Some("Type a query to search YouTube.".to_owned()),
                ));
            }
            req
        } else {
            section
                .default_request()
                .ok_or_else(|| ServiceError::InvalidArgument("missing section request".to_owned()))?
        };

        let mut collected: Vec<VodCatalogItem> = Vec::new();
        let mut seen_ids = HashSet::new();
        let mut current_request = Some(initial_request);
        let mut pending_next_token: Option<String> = None;
        let mut pages_fetched = 0usize;
        let needed = offset.saturating_add(effective_limit);

        while let Some(req) = current_request.take() {
            if pages_fetched >= MAX_AUTO_PAGES {
                pending_next_token = request_page_token(&req).map(str::to_owned);
                break;
            }
            pages_fetched += 1;

            let page = match self.client.execute(&req, account) {
                Ok(resp) => resp,
                Err(YouTubeClientError::Auth(message)) => {
                    if collected.is_empty() {
                        let card =
                            classify_failure_card(section, folder_id.is_some(), true, account);
                        return Ok(self.empty_response(
                            section,
                            folder_id.map(str::to_owned),
                            card,
                            locale,
                            targets,
                            Some(message),
                        ));
                    }
                    break;
                }
                Err(YouTubeClientError::Api { code, message }) => {
                    let refused = code == 400
                        || code == 401
                        || code == 403
                        || message.to_ascii_lowercase().starts_with("invalid");
                    if collected.is_empty() {
                        let card =
                            classify_failure_card(section, folder_id.is_some(), refused, account);
                        return Ok(self.empty_response(
                            section,
                            folder_id.map(str::to_owned),
                            card,
                            locale,
                            targets,
                            Some(message),
                        ));
                    }
                    break;
                }
                Err(e) => {
                    if collected.is_empty() {
                        return Ok(self.empty_response(
                            section,
                            folder_id.map(str::to_owned),
                            YouTubeStateCard::Error,
                            locale,
                            targets,
                            Some(e.to_string()),
                        ));
                    }
                    break;
                }
            };

            let mut added_any = false;
            for item in page.items.into_iter().take(MAX_ENTRIES_PER_PAGE) {
                let normalized = normalize_catalog_item(item);
                if seen_ids.insert(normalized.id.clone()) {
                    collected.push(normalized);
                    added_any = true;
                }
            }

            let next_tok = page
                .next_page_token
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());

            if added_any && let Some(tok) = next_tok {
                if collected.len() >= needed {
                    pending_next_token = Some(tok);
                    break;
                }
                current_request = Some(with_page_token(&req, tok));
            } else {
                pending_next_token = None;
                break;
            }
        }

        if let Some(f) = filter
            && let Some(kind_filter) = parse_search_kind_str(f)
            && section == YouTubeSection::Search
        {
            collected.retain(|item| match kind_filter {
                SearchKind::Video => item.kind == VodKind::YoutubeVideo,
                SearchKind::Channel => item.kind == VodKind::YoutubeChannel,
                SearchKind::Playlist => item.kind == VodKind::YoutubePlaylist,
                SearchKind::Live => {
                    item.kind == VodKind::YoutubeVideo && item.is_live == Some(true)
                }
            });
        }

        if collected.is_empty() {
            let card = if folder_id.is_none()
                && section.needs_channel()
                && account.has_channel == YtHasChannel::No
            {
                YouTubeStateCard::NoChannel
            } else if !account.keys_configured {
                YouTubeStateCard::NeedKey
            } else {
                YouTubeStateCard::Empty
            };
            return Ok(self.empty_response(
                section,
                folder_id.map(str::to_owned),
                card,
                locale,
                targets,
                None,
            ));
        }

        let has_more = pending_next_token.is_some();
        let total = if has_more {
            collected.len() + 1
        } else {
            collected.len()
        };

        let start = offset.min(collected.len());
        let end = start.saturating_add(effective_limit).min(collected.len());
        let items = collected[start..end].to_vec();

        Ok(YouTubeCatalogResponse {
            event: CoreEvent::CatalogSlice {
                source: SourceApp::Youtube,
                section: section.as_str().to_owned(),
                folder_id: folder_id.map(str::to_owned),
                items,
                total,
                offset: start,
                genres: Some(youtube_search_chips(locale)),
                sort_modes: None,
                categories: None,
                request_id: None,
                filter: filter
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                sort: None,
                query: query
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                stale: Some(false),
                revalidating: Some(false),
                fetched_at_ms: Some(now_s * 1000),
            },
            state_card: YouTubeStateCard::None,
            message: None,
            has_more,
            discovered_routes: targets,
        })
    }

    fn empty_response(
        &self,
        section: YouTubeSection,
        folder_id: Option<String>,
        card: YouTubeStateCard,
        locale: LocaleCode,
        discovered_routes: BTreeMap<String, String>,
        detail: Option<String>,
    ) -> YouTubeCatalogResponse {
        let message = state_card_message(card, detail.as_deref());
        YouTubeCatalogResponse {
            event: CoreEvent::CatalogSlice {
                source: SourceApp::Youtube,
                section: section.as_str().to_owned(),
                folder_id,
                items: Vec::new(),
                total: 0,
                offset: 0,
                genres: Some(youtube_search_chips(locale)),
                sort_modes: None,
                categories: None,
                request_id: None,
                filter: None,
                sort: None,
                query: None,
                stale: Some(false),
                revalidating: Some(false),
                fetched_at_ms: None,
            },
            state_card: card,
            message,
            has_more: false,
            discovered_routes,
        }
    }
}

fn normalize_catalog_item(mut item: VodCatalogItem) -> VodCatalogItem {
    let cleaned_title = clean_youtube_text(&item.title);
    item.title = if cleaned_title.is_empty() {
        "Untitled".to_owned()
    } else {
        cleaned_title.chars().take(120).collect()
    };
    item.subtitle = item
        .subtitle
        .as_deref()
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("untitled"))
        .map(|s| s.chars().take(60).collect());
    item.description = item
        .description
        .as_deref()
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(300).collect());
    item.channel_title = item
        .channel_title
        .as_deref()
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("untitled"))
        .map(|s| s.chars().take(60).collect());
    if item.poster_uri.is_empty()
        && item.kind == VodKind::YoutubeVideo
        && item.id.len() == 11
    {
        item.poster_uri = format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", item.id);
    }
    item.channel_id = None;
    item.start_ms = None;
    item
}

fn normalize_folder_request(folder_id: &str) -> YouTubeApiRequest {
    let trimmed = folder_id.trim();
    if let Some(browse_id) = trimmed.strip_prefix("browse:") {
        YouTubeApiRequest::Browse {
            browse_id: browse_id.trim().to_owned(),
            params: None,
            page_token: None,
        }
    } else if let Some(playlist_id) = trimmed.strip_prefix("playlist:") {
        YouTubeApiRequest::PlaylistItems {
            playlist_id: playlist_id.trim().to_owned(),
            page_token: None,
        }
    } else if trimmed.starts_with("UC") && trimmed.len() >= 12 {
        YouTubeApiRequest::Browse {
            browse_id: trimmed.to_owned(),
            params: None,
            page_token: None,
        }
    } else {
        let playlist_id = trimmed.strip_prefix("VL").unwrap_or(trimmed).to_owned();
        YouTubeApiRequest::PlaylistItems {
            playlist_id,
            page_token: None,
        }
    }
}

fn with_page_token(req: &YouTubeApiRequest, token: String) -> YouTubeApiRequest {
    match req {
        YouTubeApiRequest::Browse {
            browse_id, params, ..
        } => YouTubeApiRequest::Browse {
            browse_id: browse_id.clone(),
            params: params.clone(),
            page_token: Some(token),
        },
        YouTubeApiRequest::Search {
            query,
            search_kind,
            order,
            ..
        } => YouTubeApiRequest::Search {
            query: query.clone(),
            search_kind: *search_kind,
            order: order.clone(),
            page_token: Some(token),
        },
        YouTubeApiRequest::PlaylistItems { playlist_id, .. } => YouTubeApiRequest::PlaylistItems {
            playlist_id: playlist_id.clone(),
            page_token: Some(token),
        },
        YouTubeApiRequest::VideoDetails { video_ids } => YouTubeApiRequest::VideoDetails {
            video_ids: video_ids.clone(),
        },
    }
}

fn request_page_token(req: &YouTubeApiRequest) -> Option<&str> {
    match req {
        YouTubeApiRequest::Browse { page_token, .. }
        | YouTubeApiRequest::Search { page_token, .. }
        | YouTubeApiRequest::PlaylistItems { page_token, .. } => page_token.as_deref(),
        YouTubeApiRequest::VideoDetails { .. } => None,
    }
}

fn parse_search_kind_str(raw: &str) -> Option<SearchKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "video" => Some(SearchKind::Video),
        "channel" => Some(SearchKind::Channel),
        "playlist" => Some(SearchKind::Playlist),
        "live" => Some(SearchKind::Live),
        _ => None,
    }
}

fn search_kind_str(kind: SearchKind) -> &'static str {
    match kind {
        SearchKind::Video => "video",
        SearchKind::Channel => "channel",
        SearchKind::Playlist => "playlist",
        SearchKind::Live => "live",
    }
}

fn classify_failure_card(
    section: YouTubeSection,
    in_folder: bool,
    refused: bool,
    account: &YouTubeAccountContext,
) -> YouTubeStateCard {
    if !in_folder && section.needs_channel() && account.has_channel == YtHasChannel::No {
        return YouTubeStateCard::NoChannel;
    }
    if refused && !account.keys_configured {
        return YouTubeStateCard::NeedKey;
    }
    if section.needs_login() && !account.signed_in {
        return YouTubeStateCard::SignIn;
    }
    YouTubeStateCard::Error
}

fn state_card_message(card: YouTubeStateCard, detail: Option<&str>) -> Option<StateCardMessage> {
    match card {
        YouTubeStateCard::None => None,
        YouTubeStateCard::NeedKey => Some(StateCardMessage {
            title: "Set up your Google key".to_owned(),
            text: "Open the Media Stick page on your phone: Accounts > YouTube > Keys".to_owned(),
            action: "Try again".to_owned(),
        }),
        YouTubeStateCard::SignIn => Some(StateCardMessage {
            title: "Sign in to see your videos".to_owned(),
            text: "Sign in once: a code appears here, you type it on your phone.".to_owned(),
            action: "Sign in to YouTube".to_owned(),
        }),
        YouTubeStateCard::NoChannel => Some(StateCardMessage {
            title: "No YouTube channel".to_owned(),
            text: "This Google account has no YouTube channel, so this is empty.".to_owned(),
            action: "Try again".to_owned(),
        }),
        YouTubeStateCard::Empty => Some(StateCardMessage {
            title: "Nothing here".to_owned(),
            text: detail
                .map(str::to_owned)
                .unwrap_or_else(|| "No videos found in this section.".to_owned()),
            action: "Try again".to_owned(),
        }),
        YouTubeStateCard::Error => Some(StateCardMessage {
            title: "YouTube did not answer".to_owned(),
            text: detail
                .map(|d| format!("{d} Check the network and try again."))
                .unwrap_or_else(|| "Check the network and try again.".to_owned()),
            action: "Try again".to_owned(),
        }),
    }
}

/// Deterministic `YouTubeApiClient` backed by recorded direct YouTube API JSON fixtures.
pub struct MockYouTubeClient {
    responses: Mutex<HashMap<String, Result<YouTubePageResponse, YouTubeClientError>>>,
    calls: Mutex<Vec<YouTubeApiRequest>>,
}

impl MockYouTubeClient {
    pub fn new() -> Self {
        Self {
            responses: Mutex::new(HashMap::new()),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn from_default_fixture() -> Self {
        Self::from_fixture_json(include_str!("../fixtures/directories.json"))
            .expect("valid default youtube fixtures JSON")
    }

    pub fn with_default_fixtures() -> Self {
        Self::from_default_fixture()
    }

    pub fn from_fixture_json(raw: &str) -> Result<Self, YouTubeClientError> {
        let fixture_json: Value = serde_json::from_str(raw)
            .map_err(|e| YouTubeClientError::Format(format!("invalid fixture JSON: {e}")))?;
        let map = fixture_json
            .as_object()
            .ok_or_else(|| YouTubeClientError::Format("fixture root must be object".to_owned()))?;
        let client = Self::new();
        for (key, value) in map {
            let parsed = parse_fixture_entry(value)?;
            client.insert_response(key.clone(), parsed);
        }
        Ok(client)
    }

    pub fn request_key(req: &YouTubeApiRequest) -> String {
        match req {
            YouTubeApiRequest::Browse {
                browse_id,
                page_token,
                ..
            } => match page_token.as_deref().filter(|s| !s.is_empty()) {
                Some(tok) => format!("browse:{browse_id}:page:{tok}"),
                None => format!("browse:{browse_id}"),
            },
            YouTubeApiRequest::PlaylistItems {
                playlist_id,
                page_token,
            } => match page_token.as_deref().filter(|s| !s.is_empty()) {
                Some(tok) => format!("playlist:{playlist_id}:page:{tok}"),
                None => format!("playlist:{playlist_id}"),
            },
            YouTubeApiRequest::Search {
                query,
                search_kind,
                page_token,
                ..
            } => {
                let kind = search_kind_str(*search_kind);
                let q = query.trim().to_ascii_lowercase();
                match page_token.as_deref().filter(|s| !s.is_empty()) {
                    Some(tok) => format!("search:{kind}:{q}:page:{tok}"),
                    None => format!("search:{kind}:{q}"),
                }
            }
            YouTubeApiRequest::VideoDetails { video_ids } => {
                format!("videos:{}", video_ids.join(","))
            }
        }
    }

    pub fn insert_response(&self, key: impl Into<String>, response: YouTubePageResponse) {
        if let Ok(mut guard) = self.responses.lock() {
            guard.insert(key.into(), Ok(response));
        }
    }

    pub fn insert_reply(&self, key: impl Into<String>, reply: Value) {
        let parsed = parse_fixture_entry(&reply);
        if let Ok(mut guard) = self.responses.lock() {
            guard.insert(key.into(), parsed);
        }
    }

    pub fn insert_error(&self, key: impl Into<String>, err: YouTubeClientError) {
        if let Ok(mut guard) = self.responses.lock() {
            guard.insert(key.into(), Err(err));
        }
    }

    pub fn recorded_calls(&self) -> Vec<YouTubeApiRequest> {
        self.calls.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl Default for MockYouTubeClient {
    fn default() -> Self {
        Self::new()
    }
}

impl YouTubeApiClient for MockYouTubeClient {
    fn execute(
        &self,
        req: &YouTubeApiRequest,
        _account: &YouTubeAccountContext,
    ) -> Result<YouTubePageResponse, YouTubeClientError> {
        if let Ok(mut c) = self.calls.lock() {
            c.push(req.clone());
        }
        let guard = self
            .responses
            .lock()
            .map_err(|_| YouTubeClientError::Network("mock lock poisoned".to_owned()))?;

        let exact_key = Self::request_key(req);
        if let Some(entry) = guard.get(&exact_key) {
            return entry.clone();
        }

        if let YouTubeApiRequest::Search {
            query,
            search_kind,
            page_token,
            ..
        } = req
        {
            let kind = search_kind_str(*search_kind);
            let q = query.trim().to_ascii_lowercase();
            if page_token.is_none() {
                if let Some(entry) = guard.get(&format!("search:{q}")) {
                    return entry.clone();
                }
                if let Some(entry) = guard.get(&format!("search:{kind}")) {
                    return entry.clone();
                }
            } else if let Some(tok) = page_token.as_deref()
                && let Some(entry) = guard.get(&format!("search:{kind}:page:{tok}"))
            {
                return entry.clone();
            }
        }

        Ok(YouTubePageResponse::default())
    }
}

fn parse_fixture_entry(value: &Value) -> Result<YouTubePageResponse, YouTubeClientError> {
    if value.get("items").is_some()
        && value
            .get("items")
            .and_then(Value::as_array)
            .is_some_and(|arr| arr.first().is_none_or(|first| first.get("snippet").is_none()))
    {
        return serde_json::from_value::<YouTubePageResponse>(value.clone())
            .map_err(|e| YouTubeClientError::Format(format!("invalid page fixture: {e}")));
    }
    if value.get("contents").is_some()
        || value.get("onResponseReceivedActions").is_some()
        || value.get("videoDetails").is_some()
    {
        return parse_innertube_response(
            &YouTubeApiRequest::Browse {
                browse_id: String::new(),
                params: None,
                page_token: None,
            },
            value,
        );
    }
    parse_data_api_v3_response(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_youtube_text_strips_html_entities_zero_width_and_collapses_whitespace() {
        let dirty = "  <b>Rust</b> &amp; DRM/KMS <br/> Demo\u{200B}\u{202E}  2 < 3  ";
        assert_eq!(clean_youtube_text(dirty), "Rust & DRM/KMS Demo 2 < 3");
    }

    #[test]
    fn build_youtube_search_request_sanitizes_query_and_preserves_fields() {
        let req = build_youtube_search_request(
            "  <i>ambient   4k</i>\u{200B} ",
            SearchKind::Live,
            Some(" date "),
            Some(" TOKEN_2 "),
        );
        assert_eq!(
            req,
            YouTubeApiRequest::Search {
                query: "ambient 4k".to_owned(),
                search_kind: SearchKind::Live,
                order: Some("date".to_owned()),
                page_token: Some("TOKEN_2".to_owned()),
            }
        );
    }

    #[test]
    fn arc_dyn_youtube_api_client_executes_cleanly() {
        let client: Arc<dyn YouTubeApiClient> = Arc::new(MockYouTubeClient::from_default_fixture());
        let svc = YouTubeService::new(client);
        let resp = svc
            .load_catalog(
                "recommendations",
                None,
                None,
                None,
                None,
                0,
                10,
                LocaleCode::En,
                &YouTubeAccountContext::default(),
            )
            .unwrap();
        assert_eq!(resp.state_card, YouTubeStateCard::None);
        if let CoreEvent::CatalogSlice { items, .. } = resp.event {
            assert_eq!(items.len(), 3);
        } else {
            panic!("expected CatalogSlice");
        }
    }

    #[test]
    fn from_fixture_json_parses_custom_fixture() {
        let raw = r#"{
            "browse:FEtrending": {
                "items": [
                    {
                        "id": "abc123def45",
                        "kind": "youtube_video",
                        "title": "Custom <b>Fixture</b>",
                        "posterUri": "https://i.ytimg.com/vi/abc123def45/hqdefault.jpg"
                    }
                ]
            }
        }"#;
        let client = MockYouTubeClient::from_fixture_json(raw).unwrap();
        let svc = YouTubeService::new(client);
        let resp = svc
            .load_catalog(
                "trending",
                None,
                None,
                None,
                None,
                0,
                5,
                LocaleCode::En,
                &YouTubeAccountContext::default(),
            )
            .unwrap();
        if let CoreEvent::CatalogSlice { items, .. } = resp.event {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].title, "Custom Fixture");
        } else {
            panic!("expected CatalogSlice");
        }
    }

    #[test]
    fn load_video_details_returns_fixture_items() {
        let client = MockYouTubeClient::from_default_fixture();
        let svc = YouTubeService::new(client);
        let details = svc
            .load_video_details(&["dQw4w9WgXcQ".to_owned()], &YouTubeAccountContext::default())
            .unwrap();
        assert_eq!(details.len(), 1);
        assert_eq!(details[0].id, "dQw4w9WgXcQ");
        assert_eq!(details[0].duration_ms, Some(1_840_000));
    }
}

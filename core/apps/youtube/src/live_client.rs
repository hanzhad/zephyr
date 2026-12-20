use std::collections::HashSet;
use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use tvos_protocol::{SearchKind, VodCatalogItem, VodKind};
use url::Url;

use crate::service::{
    YouTubeAccountContext, YouTubeApiClient, YouTubeApiRequest, YouTubeClientError,
    YouTubePageResponse, clean_youtube_text,
};
use crate::stream_extractor::{
    InnertubePlayerHttp, ResolvedYouTubeStream, StreamExtractError, StreamPreferences,
    extract_stream,
};

const INNERTUBE_BASE: &str = "https://www.youtube.com/youtubei/v1";
const DATA_API_BASE: &str = "https://www.googleapis.com/youtube/v3";
const USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const INNERTUBE_CLIENT_NAME: &str = "WEB";
const INNERTUBE_CLIENT_VERSION: &str = "2.20250101.00.00";
const MAX_DURATION_SECS: i64 = 7 * 86_400;

/// Direct YouTube API client supporting both YouTube InnerTube HTTPS endpoints
/// (`https://www.youtube.com/youtubei/v1/{browse,search,next}`) and YouTube Data API v3
/// (`https://www.googleapis.com/youtube/v3/...`) when an API key is configured.
/// Uses `curl -sS --max-time 8` with zero extra Cargo dependencies.
#[derive(Debug, Clone, Default)]
pub struct LiveYouTubeClient {
    api_key: Option<String>,
    oauth_token: Option<String>,
    innertube_client_name: Option<String>,
}

impl LiveYouTubeClient {
    pub fn new() -> Self {
        let api_key = std::env::var("YOUTUBE_API_KEY")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let oauth_token = std::env::var("YOUTUBE_OAUTH_TOKEN")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        Self {
            api_key,
            oauth_token,
            innertube_client_name: None,
        }
    }

    pub fn with_api_key(api_key: impl Into<String>) -> Self {
        let mut client = Self::new();
        let trimmed = api_key.into().trim().to_owned();
        if !trimmed.is_empty() {
            client.api_key = Some(trimmed);
        }
        client
    }

    pub fn with_oauth_token(mut self, token: impl Into<String>) -> Self {
        let trimmed = token.into().trim().to_owned();
        if !trimmed.is_empty() {
            self.oauth_token = Some(trimmed);
        }
        self
    }

    pub fn with_innertube_client_name(mut self, name: impl Into<String>) -> Self {
        let trimmed = name.into().trim().to_owned();
        if !trimmed.is_empty() {
            self.innertube_client_name = Some(trimmed);
        }
        self
    }

    fn client_name(&self) -> &str {
        self.innertube_client_name
            .as_deref()
            .unwrap_or(INNERTUBE_CLIENT_NAME)
    }

    fn execute_innertube(
        &self,
        req: &YouTubeApiRequest,
    ) -> Result<YouTubePageResponse, YouTubeClientError> {
        let (endpoint, body) = build_innertube_request(req, self.client_name());
        let url = format!("{INNERTUBE_BASE}/{endpoint}?prettyPrint=false");
        let (status, json_body) =
            curl_json_post(&url, &body, self.oauth_token.as_deref())?;
        if status == 401 || status == 403 {
            return Err(YouTubeClientError::Auth(format!(
                "YouTube InnerTube returned HTTP {status}"
            )));
        }
        if status >= 400 {
            let msg = extract_api_error_message(&json_body)
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(YouTubeClientError::Api {
                code: i64::from(status),
                message: msg,
            });
        }
        parse_innertube_response(req, &json_body)
    }

    fn execute_data_api_v3(
        &self,
        req: &YouTubeApiRequest,
        api_key: &str,
    ) -> Result<YouTubePageResponse, YouTubeClientError> {
        let url = build_data_api_v3_url(req, api_key)?;
        let (status, json_body) = curl_json_get(&url, self.oauth_token.as_deref())?;
        if status == 401 || status == 403 {
            let msg = extract_api_error_message(&json_body)
                .unwrap_or_else(|| format!("YouTube Data API v3 returned HTTP {status}"));
            return Err(YouTubeClientError::Auth(msg));
        }
        if status >= 400 {
            let msg = extract_api_error_message(&json_body)
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(YouTubeClientError::Api {
                code: i64::from(status),
                message: msg,
            });
        }
        parse_data_api_v3_response(&json_body)
    }

    pub fn resolve_stream(
        &self,
        video_id: &str,
        prefs: StreamPreferences,
    ) -> Result<ResolvedYouTubeStream, StreamExtractError> {
        extract_stream(self, video_id, prefs)
    }
}

impl InnertubePlayerHttp for LiveYouTubeClient {
    fn post_player(&self, url: &str, body: &Value) -> Result<(u16, Value), StreamExtractError> {
        curl_json_post(url, body, self.oauth_token.as_deref())
            .map_err(|e| StreamExtractError::Http(e.to_string()))
    }
}

impl YouTubeApiClient for LiveYouTubeClient {
    fn execute(
        &self,
        req: &YouTubeApiRequest,
        account: &YouTubeAccountContext,
    ) -> Result<YouTubePageResponse, YouTubeClientError> {
        if account.keys_configured
            && let Some(key) = self.api_key.as_deref()
            && supports_data_api_v3(req, self.oauth_token.is_some())
        {
            return self.execute_data_api_v3(req, key);
        }
        self.execute_innertube(req)
    }
}

fn supports_data_api_v3(req: &YouTubeApiRequest, has_oauth: bool) -> bool {
    match req {
        YouTubeApiRequest::Search { .. }
        | YouTubeApiRequest::PlaylistItems { .. }
        | YouTubeApiRequest::VideoDetails { .. } => true,
        YouTubeApiRequest::Browse { browse_id, .. } => match browse_id.as_str() {
            "FEtrending" => true,
            "FEsubscriptions" | "FElibrary" => has_oauth,
            id if id.starts_with("UC") && id.len() >= 12 => true,
            _ => false,
        },
    }
}

pub fn build_innertube_request(req: &YouTubeApiRequest, client_name: &str) -> (&'static str, Value) {
    let client_version = if client_name == "TVHTML5" {
        "7.20250101.00.00"
    } else {
        INNERTUBE_CLIENT_VERSION
    };
    let context = json!({
        "client": {
            "clientName": client_name,
            "clientVersion": client_version,
            "hl": "en",
            "gl": "US"
        }
    });

    match req {
        YouTubeApiRequest::Browse {
            browse_id,
            params,
            page_token,
        } => {
            let mut body = serde_json::Map::new();
            body.insert("context".to_owned(), context);
            if let Some(tok) = page_token.as_deref().filter(|s| !s.is_empty()) {
                body.insert("continuation".to_owned(), json!(tok));
            } else {
                body.insert("browseId".to_owned(), json!(browse_id));
                if let Some(p) = params.as_deref().filter(|s| !s.is_empty()) {
                    body.insert("params".to_owned(), json!(p));
                }
            }
            ("browse", Value::Object(body))
        }
        YouTubeApiRequest::PlaylistItems {
            playlist_id,
            page_token,
        } => {
            let mut body = serde_json::Map::new();
            body.insert("context".to_owned(), context);
            if let Some(tok) = page_token.as_deref().filter(|s| !s.is_empty()) {
                body.insert("continuation".to_owned(), json!(tok));
            } else {
                let browse_id = if playlist_id.starts_with("VL") {
                    playlist_id.clone()
                } else {
                    format!("VL{playlist_id}")
                };
                body.insert("browseId".to_owned(), json!(browse_id));
            }
            ("browse", Value::Object(body))
        }
        YouTubeApiRequest::Search {
            query,
            search_kind,
            order,
            page_token,
        } => {
            let mut body = serde_json::Map::new();
            body.insert("context".to_owned(), context);
            if let Some(tok) = page_token.as_deref().filter(|s| !s.is_empty()) {
                body.insert("continuation".to_owned(), json!(tok));
            } else {
                body.insert("query".to_owned(), json!(query));
                if let Some(sp) = innertube_search_params(*search_kind, order.as_deref()) {
                    body.insert("params".to_owned(), json!(sp));
                }
            }
            ("search", Value::Object(body))
        }
        YouTubeApiRequest::VideoDetails { video_ids } => {
            let video_id = video_ids.first().map(String::as_str).unwrap_or("");
            let body = json!({
                "context": context,
                "videoId": video_id
            });
            ("next", body)
        }
    }
}

fn innertube_search_params(kind: SearchKind, order: Option<&str>) -> Option<&'static str> {
    let by_date = matches!(order, Some("date") | Some("upload_date"));
    match (kind, by_date) {
        (SearchKind::Video, false) => Some("EgIQAQ=="),
        (SearchKind::Video, true) => Some("CAI%3D"),
        (SearchKind::Channel, _) => Some("EgIQAg=="),
        (SearchKind::Playlist, _) => Some("EgIQAw=="),
        (SearchKind::Live, _) => Some("EgJAAQ=="),
    }
}

pub fn build_data_api_v3_url(
    req: &YouTubeApiRequest,
    api_key: &str,
) -> Result<String, YouTubeClientError> {
    let mut url = match req {
        YouTubeApiRequest::Search {
            query,
            search_kind,
            order,
            page_token,
        } => {
            let mut u = Url::parse(&format!("{DATA_API_BASE}/search"))
                .map_err(|e| YouTubeClientError::Format(e.to_string()))?;
            let kind_str = match search_kind {
                SearchKind::Video | SearchKind::Live => "video",
                SearchKind::Channel => "channel",
                SearchKind::Playlist => "playlist",
            };
            let mut qp = u.query_pairs_mut();
            qp.append_pair("part", "snippet")
                .append_pair("maxResults", "25")
                .append_pair("q", query)
                .append_pair("type", kind_str);
            if *search_kind == SearchKind::Live {
                qp.append_pair("eventType", "live");
            }
            if let Some(ord) = order.as_deref().filter(|s| !s.is_empty()) {
                qp.append_pair("order", ord);
            }
            if let Some(tok) = page_token.as_deref().filter(|s| !s.is_empty()) {
                qp.append_pair("pageToken", tok);
            }
            qp.append_pair("key", api_key);
            drop(qp);
            u
        }
        YouTubeApiRequest::PlaylistItems {
            playlist_id,
            page_token,
        } => {
            let mut u = Url::parse(&format!("{DATA_API_BASE}/playlistItems"))
                .map_err(|e| YouTubeClientError::Format(e.to_string()))?;
            let mut qp = u.query_pairs_mut();
            qp.append_pair("part", "snippet,contentDetails")
                .append_pair("maxResults", "25")
                .append_pair("playlistId", playlist_id);
            if let Some(tok) = page_token.as_deref().filter(|s| !s.is_empty()) {
                qp.append_pair("pageToken", tok);
            }
            qp.append_pair("key", api_key);
            drop(qp);
            u
        }
        YouTubeApiRequest::VideoDetails { video_ids } => {
            let mut u = Url::parse(&format!("{DATA_API_BASE}/videos"))
                .map_err(|e| YouTubeClientError::Format(e.to_string()))?;
            let joined = video_ids.join(",");
            let mut qp = u.query_pairs_mut();
            qp.append_pair("part", "snippet,contentDetails,statistics,liveStreamingDetails")
                .append_pair("id", &joined)
                .append_pair("key", api_key);
            drop(qp);
            u
        }
        YouTubeApiRequest::Browse {
            browse_id,
            page_token,
            ..
        } => match browse_id.as_str() {
            "FEtrending" => {
                let mut u = Url::parse(&format!("{DATA_API_BASE}/videos"))
                    .map_err(|e| YouTubeClientError::Format(e.to_string()))?;
                let mut qp = u.query_pairs_mut();
                qp.append_pair("part", "snippet,contentDetails,statistics,liveStreamingDetails")
                    .append_pair("chart", "mostPopular")
                    .append_pair("maxResults", "25");
                if let Some(tok) = page_token.as_deref().filter(|s| !s.is_empty()) {
                    qp.append_pair("pageToken", tok);
                }
                qp.append_pair("key", api_key);
                drop(qp);
                u
            }
            "FElibrary" => {
                let mut u = Url::parse(&format!("{DATA_API_BASE}/playlists"))
                    .map_err(|e| YouTubeClientError::Format(e.to_string()))?;
                let mut qp = u.query_pairs_mut();
                qp.append_pair("part", "snippet,contentDetails")
                    .append_pair("mine", "true")
                    .append_pair("maxResults", "25");
                if let Some(tok) = page_token.as_deref().filter(|s| !s.is_empty()) {
                    qp.append_pair("pageToken", tok);
                }
                qp.append_pair("key", api_key);
                drop(qp);
                u
            }
            "FEsubscriptions" => {
                let mut u = Url::parse(&format!("{DATA_API_BASE}/subscriptions"))
                    .map_err(|e| YouTubeClientError::Format(e.to_string()))?;
                let mut qp = u.query_pairs_mut();
                qp.append_pair("part", "snippet,contentDetails")
                    .append_pair("mine", "true")
                    .append_pair("maxResults", "25");
                if let Some(tok) = page_token.as_deref().filter(|s| !s.is_empty()) {
                    qp.append_pair("pageToken", tok);
                }
                qp.append_pair("key", api_key);
                drop(qp);
                u
            }
            channel_id => {
                let mut u = Url::parse(&format!("{DATA_API_BASE}/search"))
                    .map_err(|e| YouTubeClientError::Format(e.to_string()))?;
                let mut qp = u.query_pairs_mut();
                qp.append_pair("part", "snippet")
                    .append_pair("channelId", channel_id)
                    .append_pair("order", "date")
                    .append_pair("type", "video")
                    .append_pair("maxResults", "25");
                if let Some(tok) = page_token.as_deref().filter(|s| !s.is_empty()) {
                    qp.append_pair("pageToken", tok);
                }
                qp.append_pair("key", api_key);
                drop(qp);
                u
            }
        },
    };
    let _ = &mut url;
    Ok(url.into())
}

pub fn parse_innertube_response(
    req: &YouTubeApiRequest,
    raw: &Value,
) -> Result<YouTubePageResponse, YouTubeClientError> {
    if let Some(err) = raw.get("error") {
        let code = err.get("code").and_then(Value::as_i64).unwrap_or(500);
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .map(clean_youtube_text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "YouTube InnerTube error".to_owned());
        if code == 401 || code == 403 {
            return Err(YouTubeClientError::Auth(msg));
        }
        return Err(YouTubeClientError::Api { code, message: msg });
    }

    let mut items = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut next_page_token = None;

    if matches!(req, YouTubeApiRequest::VideoDetails { .. })
        && let Some(details) = raw.get("videoDetails")
        && let Some(item) = parse_video_details_obj(details)
    {
        seen_ids.insert(item.id.clone());
        items.push(item);
    }

    collect_innertube_nodes(raw, &mut items, &mut seen_ids, &mut next_page_token);

    Ok(YouTubePageResponse {
        items,
        next_page_token,
    })
}

fn collect_innertube_nodes(
    node: &Value,
    items: &mut Vec<VodCatalogItem>,
    seen_ids: &mut HashSet<String>,
    next_page_token: &mut Option<String>,
) {
    match node {
        Value::Object(map) => {
            for key in [
                "videoRenderer",
                "compactVideoRenderer",
                "gridVideoRenderer",
                "playlistVideoRenderer",
                "reelItemRenderer",
            ] {
                if let Some(v) = map.get(key)
                    && let Some(item) = parse_innertube_video_renderer(v)
                    && seen_ids.insert(item.id.clone())
                {
                    items.push(item);
                }
            }
            for key in ["channelRenderer", "gridChannelRenderer"] {
                if let Some(v) = map.get(key)
                    && let Some(item) = parse_innertube_channel_renderer(v)
                    && seen_ids.insert(item.id.clone())
                {
                    items.push(item);
                }
            }
            for key in ["playlistRenderer", "gridPlaylistRenderer"] {
                if let Some(v) = map.get(key)
                    && let Some(item) = parse_innertube_playlist_renderer(v)
                    && seen_ids.insert(item.id.clone())
                {
                    items.push(item);
                }
            }
            if next_page_token.is_none() {
                if let Some(cont) = map.get("continuationItemRenderer")
                    && let Some(tok) = cont
                        .pointer("/continuationEndpoint/continuationCommand/token")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                {
                    *next_page_token = Some(tok.to_owned());
                } else if let Some(tok) = map
                    .get("nextContinuationData")
                    .and_then(|d| d.get("continuation"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    *next_page_token = Some(tok.to_owned());
                }
            }

            for child in map.values() {
                collect_innertube_nodes(child, items, seen_ids, next_page_token);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_innertube_nodes(child, items, seen_ids, next_page_token);
            }
        }
        _ => {}
    }
}

fn parse_innertube_video_renderer(v: &Value) -> Option<VodCatalogItem> {
    let video_id = v
        .get("videoId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();

    let title = extract_innertube_text(v.get("title").or_else(|| v.get("headline")))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Untitled".to_owned());

    let channel = extract_innertube_text(
        v.get("ownerText")
            .or_else(|| v.get("shortBylineText"))
            .or_else(|| v.get("longBylineText")),
    )
    .filter(|s| !s.eq_ignore_ascii_case("untitled"));

    let description = extract_innertube_text(v.get("descriptionSnippet"))
        .or_else(|| {
            v.get("detailedMetadataSnippets")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|s| extract_innertube_text(s.get("snippetText")))
        })
        .filter(|s| !s.is_empty());

    let poster_uri = extract_best_thumbnail(v.get("thumbnail"))
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"));

    let duration_secs = v
        .get("lengthSeconds")
        .and_then(parse_i64_value)
        .or_else(|| {
            extract_innertube_text(v.get("lengthText")).and_then(|s| parse_hms_duration(&s))
        })
        .filter(|&d| (1..=MAX_DURATION_SECS).contains(&d));

    let view_count = extract_innertube_text(
        v.get("viewCountText").or_else(|| v.get("shortViewCountText")),
    )
    .and_then(|s| parse_view_count(&s));

    let is_live = has_live_badge(v);

    Some(VodCatalogItem {
        id: video_id,
        kind: VodKind::YoutubeVideo,
        title: truncate_chars(&title, 120),
        subtitle: channel.as_ref().map(|c| truncate_chars(c, 60)),
        description: description.map(|d| truncate_chars(&d, 300)),
        poster_uri,
        banner_uri: None,
        duration_ms: duration_secs.map(|s| s * 1000),
        year: None,
        imdb: None,
        channel_title: channel.map(|c| truncate_chars(&c, 60)),
        published_ms: None,
        view_count,
        is_live: is_live.then_some(true),
        episode_count: None,
        favourite: None,
        seasons: None,
        channel_id: None,
        start_ms: None,
    })
}

fn parse_innertube_channel_renderer(v: &Value) -> Option<VodCatalogItem> {
    let channel_id = v
        .get("channelId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();

    let title = extract_innertube_text(v.get("title"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Channel".to_owned());

    let description = extract_innertube_text(v.get("descriptionSnippet")).filter(|s| !s.is_empty());
    let poster_uri = extract_best_thumbnail(v.get("thumbnail")).unwrap_or_default();
    let video_count = extract_innertube_text(v.get("videoCountText"))
        .and_then(|s| parse_view_count(&s))
        .and_then(|n| u32::try_from(n).ok());

    Some(VodCatalogItem {
        id: channel_id,
        kind: VodKind::YoutubeChannel,
        title: truncate_chars(&title, 120),
        subtitle: None,
        description: description.map(|d| truncate_chars(&d, 300)),
        poster_uri,
        banner_uri: None,
        duration_ms: None,
        year: None,
        imdb: None,
        channel_title: Some(truncate_chars(&title, 60)),
        published_ms: None,
        view_count: None,
        is_live: None,
        episode_count: video_count,
        favourite: None,
        seasons: None,
        channel_id: None,
        start_ms: None,
    })
}

fn parse_innertube_playlist_renderer(v: &Value) -> Option<VodCatalogItem> {
    let playlist_id = v
        .get("playlistId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();

    let title = extract_innertube_text(v.get("title"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Playlist".to_owned());

    let channel = extract_innertube_text(
        v.get("shortBylineText").or_else(|| v.get("longBylineText")),
    )
    .filter(|s| !s.eq_ignore_ascii_case("untitled"));

    let poster_uri = extract_best_thumbnail(v.get("thumbnail"))
        .or_else(|| {
            v.get("thumbnails")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|t| extract_best_thumbnail(Some(t)))
        })
        .unwrap_or_default();

    let video_count = v
        .get("videoCount")
        .and_then(parse_i64_value)
        .and_then(|n| u32::try_from(n).ok())
        .or_else(|| {
            extract_innertube_text(v.get("videoCountText").or_else(|| v.get("videoCountShortText")))
                .and_then(|s| parse_view_count(&s))
                .and_then(|n| u32::try_from(n).ok())
        });

    Some(VodCatalogItem {
        id: playlist_id,
        kind: VodKind::YoutubePlaylist,
        title: truncate_chars(&title, 120),
        subtitle: channel.as_ref().map(|c| truncate_chars(c, 60)),
        description: None,
        poster_uri,
        banner_uri: None,
        duration_ms: None,
        year: None,
        imdb: None,
        channel_title: channel.map(|c| truncate_chars(&c, 60)),
        published_ms: None,
        view_count: None,
        is_live: None,
        episode_count: video_count,
        favourite: None,
        seasons: None,
        channel_id: None,
        start_ms: None,
    })
}

fn parse_video_details_obj(v: &Value) -> Option<VodCatalogItem> {
    let video_id = v
        .get("videoId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let title = v
        .get("title")
        .and_then(Value::as_str)
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Untitled".to_owned());
    let author = v
        .get("author")
        .and_then(Value::as_str)
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty());
    let description = v
        .get("shortDescription")
        .and_then(Value::as_str)
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty());
    let poster_uri = extract_best_thumbnail(v.get("thumbnail"))
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"));
    let duration_secs = v
        .get("lengthSeconds")
        .and_then(parse_i64_value)
        .filter(|&d| (1..=MAX_DURATION_SECS).contains(&d));
    let view_count = v
        .get("viewCount")
        .and_then(parse_i64_value)
        .and_then(|n| u64::try_from(n).ok());
    let is_live = v.get("isLiveContent").and_then(Value::as_bool) == Some(true)
        || v.get("isLive").and_then(Value::as_bool) == Some(true);

    Some(VodCatalogItem {
        id: video_id,
        kind: VodKind::YoutubeVideo,
        title: truncate_chars(&title, 120),
        subtitle: author.as_ref().map(|c| truncate_chars(c, 60)),
        description: description.map(|d| truncate_chars(&d, 300)),
        poster_uri,
        banner_uri: None,
        duration_ms: duration_secs.map(|s| s * 1000),
        year: None,
        imdb: None,
        channel_title: author.map(|c| truncate_chars(&c, 60)),
        published_ms: None,
        view_count,
        is_live: is_live.then_some(true),
        episode_count: None,
        favourite: None,
        seasons: None,
        channel_id: None,
        start_ms: None,
    })
}

pub fn parse_data_api_v3_response(raw: &Value) -> Result<YouTubePageResponse, YouTubeClientError> {
    if let Some(err) = raw.get("error") {
        let code = err.get("code").and_then(Value::as_i64).unwrap_or(500);
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .map(clean_youtube_text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "YouTube Data API error".to_owned());
        if code == 401 || code == 403 {
            return Err(YouTubeClientError::Auth(msg));
        }
        return Err(YouTubeClientError::Api { code, message: msg });
    }

    let next_page_token = raw
        .get("nextPageToken")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let Some(raw_items) = raw.get("items").and_then(Value::as_array) else {
        return Ok(YouTubePageResponse {
            items: Vec::new(),
            next_page_token,
        });
    };

    let mut items = Vec::new();
    let mut seen = HashSet::new();

    for entry in raw_items {
        if let Some(item) = parse_data_api_v3_item(entry)
            && seen.insert(item.id.clone())
        {
            items.push(item);
        }
    }

    Ok(YouTubePageResponse {
        items,
        next_page_token,
    })
}

fn parse_data_api_v3_item(entry: &Value) -> Option<VodCatalogItem> {
    let kind_tag = entry.get("kind").and_then(Value::as_str).unwrap_or("");
    let snippet = entry.get("snippet");
    let content_details = entry.get("contentDetails");
    let statistics = entry.get("statistics");

    let (id, vod_kind) = match kind_tag {
        "youtube#searchResult" => {
            let id_obj = entry.get("id")?.as_object()?;
            if let Some(vid) = id_obj.get("videoId").and_then(Value::as_str) {
                (vid.to_owned(), VodKind::YoutubeVideo)
            } else if let Some(cid) = id_obj.get("channelId").and_then(Value::as_str) {
                (cid.to_owned(), VodKind::YoutubeChannel)
            } else {
                let pid = id_obj.get("playlistId").and_then(Value::as_str)?;
                (pid.to_owned(), VodKind::YoutubePlaylist)
            }
        }
        "youtube#playlistItem" => {
            let vid = snippet
                .and_then(|s| s.pointer("/resourceId/videoId"))
                .or_else(|| content_details.and_then(|c| c.get("videoId")))
                .and_then(Value::as_str)?
                .to_owned();
            (vid, VodKind::YoutubeVideo)
        }
        "youtube#playlist" => {
            let pid = entry.get("id").and_then(Value::as_str)?.to_owned();
            (pid, VodKind::YoutubePlaylist)
        }
        "youtube#subscription" => {
            let cid = snippet
                .and_then(|s| s.pointer("/resourceId/channelId"))
                .and_then(Value::as_str)?
                .to_owned();
            (cid, VodKind::YoutubeChannel)
        }
        _ => {
            let vid = entry.get("id").and_then(Value::as_str)?.to_owned();
            (vid, VodKind::YoutubeVideo)
        }
    };

    let title = snippet
        .and_then(|s| s.get("title"))
        .and_then(Value::as_str)
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Untitled".to_owned());

    let description = snippet
        .and_then(|s| s.get("description"))
        .and_then(Value::as_str)
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty())
        .map(|d| truncate_chars(&d, 300));

    let channel_title = snippet
        .and_then(|s| s.get("channelTitle"))
        .and_then(Value::as_str)
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty())
        .map(|c| truncate_chars(&c, 60));

    let poster_uri = extract_data_api_thumbnail(snippet.and_then(|s| s.get("thumbnails")))
        .or_else(|| {
            (vod_kind == VodKind::YoutubeVideo)
                .then(|| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
        })
        .unwrap_or_default();

    let duration_ms = content_details
        .and_then(|c| c.get("duration"))
        .and_then(Value::as_str)
        .and_then(parse_iso8601_duration_secs)
        .filter(|&s| (1..=MAX_DURATION_SECS).contains(&s))
        .map(|s| s * 1000);

    let view_count = statistics
        .and_then(|s| s.get("viewCount"))
        .and_then(parse_i64_value)
        .and_then(|n| u64::try_from(n).ok());

    let is_live = snippet
        .and_then(|s| s.get("liveBroadcastContent"))
        .and_then(Value::as_str)
        .is_some_and(|v| v.eq_ignore_ascii_case("live"))
        || entry.get("liveStreamingDetails").is_some_and(|l| {
            l.get("actualStartTime").is_some() && l.get("actualEndTime").is_none()
        });

    let episode_count = content_details
        .and_then(|c| c.get("itemCount").or_else(|| c.get("totalItemCount")))
        .and_then(parse_i64_value)
        .and_then(|n| u32::try_from(n).ok());

    Some(VodCatalogItem {
        id,
        kind: vod_kind,
        title: truncate_chars(&title, 120),
        subtitle: channel_title.clone(),
        description,
        poster_uri,
        banner_uri: None,
        duration_ms,
        year: None,
        imdb: None,
        channel_title,
        published_ms: None,
        view_count,
        is_live: (vod_kind == VodKind::YoutubeVideo && is_live).then_some(true),
        episode_count,
        favourite: None,
        seasons: None,
        channel_id: None,
        start_ms: None,
    })
}

fn extract_innertube_text(val: Option<&Value>) -> Option<String> {
    let v = val?;
    if let Some(simple) = v.get("simpleText").and_then(Value::as_str) {
        let cleaned = clean_youtube_text(simple);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    if let Some(runs) = v.get("runs").and_then(Value::as_array) {
        let mut combined = String::new();
        for run in runs {
            if let Some(t) = run.get("text").and_then(Value::as_str) {
                combined.push_str(t);
            }
        }
        let cleaned = clean_youtube_text(&combined);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    if let Some(s) = v.as_str() {
        let cleaned = clean_youtube_text(s);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    None
}

fn extract_best_thumbnail(val: Option<&Value>) -> Option<String> {
    let thumbs = val?.get("thumbnails")?.as_array()?;
    let mut best_url: Option<&str> = None;
    let mut best_width = 0u64;
    for item in thumbs {
        let Some(url) = item.get("url").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if url.is_empty() {
            continue;
        }
        let width = item.get("width").and_then(Value::as_u64).unwrap_or(1);
        if best_url.is_none() || width >= best_width {
            best_url = Some(url);
            best_width = width;
        }
    }
    best_url.map(normalize_thumb_url)
}

fn extract_data_api_thumbnail(val: Option<&Value>) -> Option<String> {
    let obj = val?.as_object()?;
    for key in ["maxres", "standard", "high", "medium", "default"] {
        if let Some(url) = obj
            .get(key)
            .and_then(|t| t.get("url"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(normalize_thumb_url(url));
        }
    }
    None
}

fn normalize_thumb_url(raw: &str) -> String {
    if raw.starts_with("//") {
        format!("https:{raw}")
    } else {
        raw.to_owned()
    }
}

fn has_live_badge(v: &Value) -> bool {
    if let Some(badges) = v.get("badges").and_then(Value::as_array) {
        for badge in badges {
            let style = badge
                .pointer("/metadataBadgeRenderer/style")
                .and_then(Value::as_str)
                .unwrap_or("");
            let label = badge
                .pointer("/metadataBadgeRenderer/label")
                .and_then(Value::as_str)
                .unwrap_or("");
            if style.contains("LIVE") || label.eq_ignore_ascii_case("LIVE") {
                return true;
            }
        }
    }
    if let Some(overlays) = v.get("thumbnailOverlays").and_then(Value::as_array) {
        for ov in overlays {
            let style = ov
                .pointer("/thumbnailOverlayTimeStatusRenderer/style")
                .and_then(Value::as_str)
                .unwrap_or("");
            if style.eq_ignore_ascii_case("LIVE") {
                return true;
            }
        }
    }
    false
}

fn parse_i64_value(v: &Value) -> Option<i64> {
    if let Some(i) = v.as_i64() {
        Some(i)
    } else if let Some(u) = v.as_u64() {
        i64::try_from(u).ok()
    } else if let Some(s) = v.as_str() {
        s.trim().parse::<i64>().ok()
    } else {
        None
    }
}

fn parse_hms_duration(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parts: Vec<&str> = trimmed.split(':').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut total = 0i64;
    for part in parts {
        let num = part.trim().parse::<i64>().ok()?;
        if num < 0 {
            return None;
        }
        total = total.checked_mul(60)?.checked_add(num)?;
    }
    Some(total)
}

fn parse_iso8601_duration_secs(raw: &str) -> Option<i64> {
    let rest = raw.trim().strip_prefix("PT")?;
    let mut total = 0i64;
    let mut current = String::new();
    for ch in rest.chars() {
        if ch.is_ascii_digit() {
            current.push(ch);
        } else {
            let val = current.parse::<i64>().ok()?;
            current.clear();
            let mult = match ch {
                'H' => 3600,
                'M' => 60,
                'S' => 1,
                _ => return None,
            };
            total = total.checked_add(val.checked_mul(mult)?)?;
        }
    }
    (total > 0).then_some(total)
}

fn parse_view_count(text: &str) -> Option<u64> {
    let lower = text.to_ascii_lowercase();
    let token = lower
        .split_whitespace()
        .find(|w| w.chars().any(|c| c.is_ascii_digit()))?;
    let clean: String = token.chars().filter(|c| *c != ',').collect();
    if let Some(prefix) = clean.strip_suffix('k') {
        let f = prefix.parse::<f64>().ok()?;
        return Some((f * 1_000.0).round() as u64);
    }
    if let Some(prefix) = clean.strip_suffix('m') {
        let f = prefix.parse::<f64>().ok()?;
        return Some((f * 1_000_000.0).round() as u64);
    }
    if let Some(prefix) = clean.strip_suffix('b') {
        let f = prefix.parse::<f64>().ok()?;
        return Some((f * 1_000_000_000.0).round() as u64);
    }
    let digits: String = clean.chars().filter(char::is_ascii_digit).collect();
    digits.parse::<u64>().ok()
}

fn extract_api_error_message(body: &Value) -> Option<String> {
    body.pointer("/error/message")
        .and_then(Value::as_str)
        .map(clean_youtube_text)
        .filter(|s| !s.is_empty())
}

fn truncate_chars(s: &str, limit: usize) -> String {
    s.chars().take(limit).collect()
}

fn curl_json_post(
    url: &str,
    body: &Value,
    oauth_token: Option<&str>,
) -> Result<(u16, Value), YouTubeClientError> {
    let payload = serde_json::to_vec(body)
        .map_err(|e| YouTubeClientError::Format(format!("encode request JSON: {e}")))?;

    let mut cmd = Command::new("curl");
    cmd.arg("-sS")
        .arg("--max-time")
        .arg("8")
        .arg("-w")
        .arg("\n%{http_code}")
        .arg("-X")
        .arg("POST")
        .arg("-H")
        .arg(format!("user-agent: {USER_AGENT}"))
        .arg("-H")
        .arg("origin: https://www.youtube.com")
        .arg("-H")
        .arg("referer: https://www.youtube.com/")
        .arg("-H")
        .arg("content-type: application/json")
        .arg("-H")
        .arg("accept: application/json")
        .arg("--data-binary")
        .arg("@-");

    if let Some(tok) = oauth_token {
        cmd.arg("-H").arg(format!("authorization: Bearer {tok}"));
    }

    cmd.arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| YouTubeClientError::Network(format!("spawn curl: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&payload)
            .map_err(|e| YouTubeClientError::Network(format!("write request body: {e}")))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| YouTubeClientError::Network(format!("curl wait: {e}")))?;

    parse_curl_output(output)
}

fn curl_json_get(
    url: &str,
    oauth_token: Option<&str>,
) -> Result<(u16, Value), YouTubeClientError> {
    let mut cmd = Command::new("curl");
    cmd.arg("-sS")
        .arg("--max-time")
        .arg("8")
        .arg("-w")
        .arg("\n%{http_code}")
        .arg("-H")
        .arg(format!("user-agent: {USER_AGENT}"))
        .arg("-H")
        .arg("accept: application/json");

    if let Some(tok) = oauth_token {
        cmd.arg("-H").arg(format!("authorization: Bearer {tok}"));
    }

    let output = cmd
        .arg(url)
        .output()
        .map_err(|e| YouTubeClientError::Network(format!("spawn curl: {e}")))?;

    parse_curl_output(output)
}

fn parse_curl_output(output: std::process::Output) -> Result<(u16, Value), YouTubeClientError> {
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(YouTubeClientError::Network(format!(
            "curl failed: {}",
            stderr.trim()
        )));
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let (body_str, code_str) = raw
        .rsplit_once('\n')
        .ok_or_else(|| YouTubeClientError::Format("missing HTTP status line".to_owned()))?;
    let status: u16 = code_str
        .trim()
        .parse()
        .map_err(|_| YouTubeClientError::Format(format!("invalid HTTP status: {code_str}")))?;
    let parsed: Value = if body_str.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(body_str)
            .map_err(|e| YouTubeClientError::Format(format!("invalid YouTube JSON: {e}")))?
    };
    Ok((status, parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_innertube_requests_for_browse_search_playlist_and_details() {
        let browse = YouTubeApiRequest::Browse {
            browse_id: "FEtrending".to_owned(),
            params: Some("4gIO".to_owned()),
            page_token: None,
        };
        let (ep, body) = build_innertube_request(&browse, "WEB");
        assert_eq!(ep, "browse");
        assert_eq!(body["browseId"], "FEtrending");
        assert_eq!(body["params"], "4gIO");
        assert_eq!(body["context"]["client"]["clientName"], "WEB");

        let search = YouTubeApiRequest::Search {
            query: "ambient 4k".to_owned(),
            search_kind: SearchKind::Live,
            order: None,
            page_token: Some("CONT_2".to_owned()),
        };
        let (ep_s, body_s) = build_innertube_request(&search, "TVHTML5");
        assert_eq!(ep_s, "search");
        assert_eq!(body_s["continuation"], "CONT_2");
        assert_eq!(body_s["context"]["client"]["clientName"], "TVHTML5");

        let playlist = YouTubeApiRequest::PlaylistItems {
            playlist_id: "PL_TEST_123".to_owned(),
            page_token: None,
        };
        let (ep_p, body_p) = build_innertube_request(&playlist, "WEB");
        assert_eq!(ep_p, "browse");
        assert_eq!(body_p["browseId"], "VLPL_TEST_123");

        let details = YouTubeApiRequest::VideoDetails {
            video_ids: vec!["dQw4w9WgXcQ".to_owned()],
        };
        let (ep_d, body_d) = build_innertube_request(&details, "WEB");
        assert_eq!(ep_d, "next");
        assert_eq!(body_d["videoId"], "dQw4w9WgXcQ");
    }

    #[test]
    fn builds_data_api_v3_urls_without_exposing_legacy_routes() {
        let search_url = build_data_api_v3_url(
            &YouTubeApiRequest::Search {
                query: "rust async".to_owned(),
                search_kind: SearchKind::Live,
                order: Some("date".to_owned()),
                page_token: Some("NEXT_P".to_owned()),
            },
            "TEST_API_KEY",
        )
        .unwrap();
        assert!(search_url.starts_with("https://www.googleapis.com/youtube/v3/search?"));
        assert!(search_url.contains("eventType=live"));
        assert!(search_url.contains("order=date"));
        assert!(search_url.contains("pageToken=NEXT_P"));
        assert!(search_url.contains("key=TEST_API_KEY"));

        let playlist_url = build_data_api_v3_url(
            &YouTubeApiRequest::PlaylistItems {
                playlist_id: "PL_RUST_42".to_owned(),
                page_token: None,
            },
            "TEST_API_KEY",
        )
        .unwrap();
        assert!(playlist_url.starts_with("https://www.googleapis.com/youtube/v3/playlistItems?"));
        assert!(playlist_url.contains("playlistId=PL_RUST_42"));
    }

    #[test]
    fn parses_innertube_browse_search_and_continuation_payload() {
        let payload = json!({
            "contents": {
                "twoColumnSearchResultsRenderer": {
                    "primaryContents": {
                        "sectionListRenderer": {
                            "contents": [
                                {
                                    "itemSectionRenderer": {
                                        "contents": [
                                            {
                                                "videoRenderer": {
                                                    "videoId": "dQw4w9WgXcQ",
                                                    "title": { "runs": [{ "text": "<b>Rust</b> &amp; DRM/KMS" }] },
                                                    "ownerText": { "runs": [{ "text": "Systems Channel" }] },
                                                    "lengthText": { "simpleText": "30:40" },
                                                    "viewCountText": { "simpleText": "42,000 views" },
                                                    "thumbnail": {
                                                        "thumbnails": [
                                                            { "url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg", "width": 480 }
                                                        ]
                                                    },
                                                    "badges": [
                                                        { "metadataBadgeRenderer": { "style": "BADGE_STYLE_TYPE_LIVE_NOW", "label": "LIVE" } }
                                                    ]
                                                }
                                            },
                                            {
                                                "channelRenderer": {
                                                    "channelId": "UC123456789012",
                                                    "title": { "simpleText": "Rust Foundation" },
                                                    "videoCountText": { "simpleText": "120 videos" },
                                                    "thumbnail": {
                                                        "thumbnails": [{ "url": "//yt3.googleusercontent.com/abc", "width": 176 }]
                                                    }
                                                }
                                            },
                                            {
                                                "playlistRenderer": {
                                                    "playlistId": "PL_RUST_42",
                                                    "title": { "simpleText": "Rust Async Playlist" },
                                                    "shortBylineText": { "runs": [{ "text": "Async Guild" }] },
                                                    "videoCount": "14"
                                                }
                                            }
                                        ]
                                    }
                                },
                                {
                                    "continuationItemRenderer": {
                                        "continuationEndpoint": {
                                            "continuationCommand": { "token": "CONT_TOKEN_99" }
                                        }
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });

        let parsed = parse_innertube_response(
            &YouTubeApiRequest::Search {
                query: "rust".to_owned(),
                search_kind: SearchKind::Video,
                order: None,
                page_token: None,
            },
            &payload,
        )
        .unwrap();

        assert_eq!(parsed.next_page_token.as_deref(), Some("CONT_TOKEN_99"));
        assert_eq!(parsed.items.len(), 3);
        assert_eq!(parsed.items[0].id, "dQw4w9WgXcQ");
        assert_eq!(parsed.items[0].kind, VodKind::YoutubeVideo);
        assert_eq!(parsed.items[0].title, "Rust & DRM/KMS");
        assert_eq!(parsed.items[0].duration_ms, Some(1_840_000));
        assert_eq!(parsed.items[0].view_count, Some(42_000));
        assert_eq!(parsed.items[0].is_live, Some(true));

        assert_eq!(parsed.items[1].id, "UC123456789012");
        assert_eq!(parsed.items[1].kind, VodKind::YoutubeChannel);
        assert_eq!(
            parsed.items[1].poster_uri,
            "https://yt3.googleusercontent.com/abc"
        );
        assert_eq!(parsed.items[1].episode_count, Some(120));

        assert_eq!(parsed.items[2].id, "PL_RUST_42");
        assert_eq!(parsed.items[2].kind, VodKind::YoutubePlaylist);
        assert_eq!(parsed.items[2].episode_count, Some(14));
    }

    #[test]
    fn parses_data_api_v3_search_and_video_details_payload() {
        let payload = json!({
            "nextPageToken": "CBkQAA",
            "items": [
                {
                    "kind": "youtube#video",
                    "id": "M7lc1UVf-VE",
                    "snippet": {
                        "title": "YouTube Player API &amp; Embeds",
                        "description": "Demo video",
                        "channelTitle": "Google Developers",
                        "liveBroadcastContent": "none",
                        "thumbnails": {
                            "high": { "url": "https://i.ytimg.com/vi/M7lc1UVf-VE/hqdefault.jpg" }
                        }
                    },
                    "contentDetails": { "duration": "PT13M20S" },
                    "statistics": { "viewCount": "123456" }
                }
            ]
        });

        let parsed = parse_data_api_v3_response(&payload).unwrap();
        assert_eq!(parsed.next_page_token.as_deref(), Some("CBkQAA"));
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].id, "M7lc1UVf-VE");
        assert_eq!(parsed.items[0].title, "YouTube Player API & Embeds");
        assert_eq!(parsed.items[0].duration_ms, Some(800_000));
        assert_eq!(parsed.items[0].view_count, Some(123_456));
        assert_eq!(parsed.items[0].is_live, None);
    }

    #[test]
    #[ignore = "requires outbound internet access to youtube.com"]
    fn live_innertube_search_smoke() {
        let client = LiveYouTubeClient::new();
        let req = YouTubeApiRequest::Search {
            query: "ambient 4k".to_owned(),
            search_kind: SearchKind::Video,
            order: None,
            page_token: None,
        };
        let resp = client
            .execute(&req, &YouTubeAccountContext::default())
            .expect("live InnerTube search");
        assert!(!resp.items.is_empty());
    }
}

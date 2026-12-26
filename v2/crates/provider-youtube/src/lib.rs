//! YouTube InnerTube media provider over injected `HttpTransport`.

use std::sync::Arc;

use contracts::common::{AssetId, AssetVariant};
use contracts::data::AssetManifestSink;
use contracts::provider::{
    DrmScheme, EpgEntry, MediaItem, MediaKind, MediaProvider, ProviderCapabilities, ProviderError,
    ProviderId, ResolvedStream,
};
use http_port::{HostPolicy, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport};
use serde_json::{json, Value};

const PROVIDER_KEY: &str = "youtube";
const INNERTUBE_SEARCH_URL: &str = "https://www.youtube.com/youtubei/v1/search?prettyPrint=false";
const INNERTUBE_PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const MAX_PREFERRED_HEIGHT: u64 = 720;
const ALLOWED_ASSET_HOSTS: &[&str] = &["www.youtube.com", "i.ytimg.com", "*.googlevideo.com"];

/// YouTube provider adapter using an injected [`HttpTransport`].
pub struct YouTubeProvider<H> {
    http: H,
    id: ProviderId,
    manifest_sink: Option<Arc<dyn AssetManifestSink>>,
}

impl<H: HttpTransport> YouTubeProvider<H> {
    /// Creates a new [`YouTubeProvider`] backed by `http`.
    pub fn new(http: H) -> Self {
        Self {
            http,
            id: ProviderId(PROVIDER_KEY.to_string()),
            manifest_sink: None,
        }
    }

    /// Configures an [`AssetManifestSink`] for registering allowlisted poster thumbnails.
    pub fn with_manifest_sink(mut self, sink: Arc<dyn AssetManifestSink>) -> Self {
        self.manifest_sink = Some(sink);
        self
    }

    fn post_json(&self, url: &str, body: Value, resource: &str) -> Result<Value, ProviderError> {
        let mut req = HttpRequest::new(HttpMethod::Post, url);
        req.headers
            .push(("Content-Type".to_string(), "application/json".to_string()));
        req.body = serde_json::to_vec(&body).map_err(|err| ProviderError::Network {
            message: format!("failed to serialize request body: {err}"),
        })?;

        let response = self.http.send(req).map_err(map_http_error)?;
        self.check_status(&response, resource)?;

        serde_json::from_slice(&response.body).map_err(|err| ProviderError::Network {
            message: format!("failed to parse YouTube JSON response: {err}"),
        })
    }

    fn check_status(&self, response: &HttpResponse, resource: &str) -> Result<(), ProviderError> {
        match response.status {
            200..=299 => Ok(()),
            401 | 403 => Err(ProviderError::AuthRequired {
                provider: self.id.clone(),
            }),
            404 => Err(ProviderError::NotFound {
                resource: resource.to_string(),
            }),
            429 => Err(ProviderError::RateLimited {
                retry_after_sec: parse_retry_after(&response.headers),
            }),
            status => Err(ProviderError::Network {
                message: format!("YouTube HTTP request failed with status {status}"),
            }),
        }
    }

    fn parse_search_items(&self, root: &Value) -> Vec<MediaItem> {
        let Some(sections) = root
            .pointer("/contents/twoColumnSearchResultsRenderer/primaryContents/sectionListRenderer/contents")
            .and_then(Value::as_array)
        else {
            return Vec::new();
        };

        let host_policy = HostPolicy::from_allowed_hosts(ALLOWED_ASSET_HOSTS.iter().copied());
        let mut items = Vec::new();
        for section in sections {
            let Some(entries) = section
                .pointer("/itemSectionRenderer/contents")
                .and_then(Value::as_array)
            else {
                continue;
            };
            for entry in entries {
                if let Some(renderer) = entry.get("videoRenderer") {
                    if let Some(item) = self.map_video_renderer(renderer, &host_policy) {
                        items.push(item);
                    }
                }
            }
        }
        items
    }

    fn map_video_renderer(
        &self,
        renderer: &Value,
        host_policy: &HostPolicy,
    ) -> Option<MediaItem> {
        let video_id = renderer
            .get("videoId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        let title = extract_title(renderer.get("title"))?;
        let is_live = has_live_badge(renderer.get("badges"));
        let duration_sec = if is_live {
            None
        } else {
            renderer
                .pointer("/lengthText/simpleText")
                .and_then(Value::as_str)
                .and_then(parse_duration_sec)
        };
        let category = renderer
            .pointer("/ownerText/runs/0/text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let poster_asset = self.register_thumbnail(video_id, renderer, host_policy);

        Some(MediaItem {
            id: video_id.to_string(),
            provider: self.id.clone(),
            kind: if is_live {
                MediaKind::LiveChannel
            } else {
                MediaKind::Movie
            },
            title,
            category,
            poster_asset,
            duration_sec,
            drm_scheme: DrmScheme::None,
        })
    }

    fn register_thumbnail(
        &self,
        video_id: &str,
        renderer: &Value,
        host_policy: &HostPolicy,
    ) -> Option<AssetId> {
        let sink = self.manifest_sink.as_ref()?;
        let url = renderer
            .pointer("/thumbnail/thumbnails")
            .and_then(Value::as_array)?
            .iter()
            .filter_map(|thumb| thumb.get("url").and_then(Value::as_str))
            .map(str::trim)
            .find(|u| !u.is_empty() && host_policy.allows_url(u))?;
        let asset_id = AssetId(format!("{}:{video_id}:poster", self.id.0));
        sink.register_url(&asset_id, AssetVariant::Poster, url);
        Some(asset_id)
    }

    fn parse_player_stream(&self, media_id: &str, root: &Value) -> Result<ResolvedStream, ProviderError> {
        let status = root
            .pointer("/playabilityStatus/status")
            .and_then(Value::as_str)
            .unwrap_or("ERROR");

        match status {
            "OK" => {}
            "LOGIN_REQUIRED" => {
                return Err(ProviderError::AuthRequired {
                    provider: self.id.clone(),
                });
            }
            _ => {
                return Err(ProviderError::NotFound {
                    resource: media_id.to_string(),
                });
            }
        }

        let streaming = root
            .get("streamingData")
            .ok_or_else(|| ProviderError::NotFound {
                resource: media_id.to_string(),
            })?;

        let formats = streaming
            .get("formats")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        if has_widevine_drm(streaming) || formats.iter().any(has_widevine_drm) {
            return Err(ProviderError::DrmUnsupported {
                scheme: DrmScheme::Widevine,
            });
        }

        if let Some(hls_url) = streaming
            .get("hlsManifestUrl")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            return Ok(ResolvedStream {
                media_id: media_id.to_string(),
                uri: hls_url.to_string(),
                drm_scheme: DrmScheme::None,
                expires_at_epoch_sec: parse_expire_epoch_sec(hls_url),
                is_live: true,
            });
        }

        let is_live = root
            .pointer("/videoDetails/isLiveContent")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let uri = select_vod_url(formats).ok_or_else(|| ProviderError::NotFound {
            resource: media_id.to_string(),
        })?;

        let expires_at_epoch_sec = parse_expire_epoch_sec(&uri);

        Ok(ResolvedStream {
            media_id: media_id.to_string(),
            uri,
            drm_scheme: DrmScheme::None,
            expires_at_epoch_sec,
            is_live,
        })
    }
}

impl<H: HttpTransport> MediaProvider for YouTubeProvider<H> {
    fn provider_id(&self) -> &ProviderId {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_live: true,
            supports_vod: true,
            supports_epg: false,
            allowed_asset_hosts: ALLOWED_ASSET_HOSTS
                .iter()
                .map(|host| (*host).to_string())
                .collect(),
            supported_drm: vec![DrmScheme::None],
        }
    }

    fn fetch_catalog(&self, scope: &str) -> Result<Vec<MediaItem>, ProviderError> {
        let body = json!({
            "context": innertube_context(),
            "query": scope.trim(),
        });
        let root = self.post_json(INNERTUBE_SEARCH_URL, body, scope)?;
        Ok(self.parse_search_items(&root))
    }

    fn fetch_epg(&self, channel_id: &str, _day_utc: &str) -> Result<Vec<EpgEntry>, ProviderError> {
        Err(ProviderError::NotFound {
            resource: format!("epg:{channel_id}"),
        })
    }

    fn resolve_stream(&self, media_id: &str) -> Result<ResolvedStream, ProviderError> {
        if !is_valid_media_id(media_id) {
            return Err(ProviderError::NotFound {
                resource: media_id.to_string(),
            });
        }

        let body = json!({
            "context": innertube_context(),
            "videoId": media_id,
        });
        let root = self.post_json(INNERTUBE_PLAYER_URL, body, media_id)?;
        self.parse_player_stream(media_id, &root)
    }
}

fn innertube_context() -> Value {
    json!({
        "client": {
            "clientName": "WEB",
            "clientVersion": "2.20250101.00.00"
        }
    })
}

fn is_valid_media_id(media_id: &str) -> bool {
    !media_id.is_empty()
        && media_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn map_http_error(err: HttpError) -> ProviderError {
    ProviderError::Network {
        message: err.to_string(),
    }
}

fn parse_retry_after(headers: &[(String, String)]) -> Option<u64> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("retry-after"))
        .and_then(|(_, v)| v.trim().parse::<u64>().ok())
}

fn extract_title(title: Option<&Value>) -> Option<String> {
    let title = title?;
    if let Some(simple) = title.get("simpleText").and_then(Value::as_str) {
        let trimmed = simple.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let runs = title.get("runs")?.as_array()?;
    let mut joined = String::new();
    for run in runs {
        if let Some(text) = run.get("text").and_then(Value::as_str) {
            joined.push_str(text);
        }
    }
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn has_live_badge(badges: Option<&Value>) -> bool {
    let Some(list) = badges.and_then(Value::as_array) else {
        return false;
    };
    list.iter().any(|badge| {
        let style = badge
            .pointer("/metadataBadgeRenderer/style")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let label = badge
            .pointer("/metadataBadgeRenderer/label")
            .and_then(Value::as_str)
            .unwrap_or_default();
        style == "BADGE_STYLE_TYPE_LIVE_NOW" || label.eq_ignore_ascii_case("LIVE")
    })
}

fn parse_duration_sec(text: &str) -> Option<u64> {
    let mut total: u64 = 0;
    let mut count = 0;
    for part in text.trim().split(':') {
        let value = part.parse::<u64>().ok()?;
        total = total.checked_mul(60)?.checked_add(value)?;
        count += 1;
    }
    (count >= 2).then_some(total)
}

fn select_vod_url(formats: &[Value]) -> Option<String> {
    let mut best: Option<(u8, u64, u64, &str)> = None;

    for format in formats {
        let Some(url) = format
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|u| !u.is_empty())
        else {
            continue;
        };

        let height = format.get("height").and_then(Value::as_u64).unwrap_or(0);
        let bitrate = format.get("bitrate").and_then(Value::as_u64).unwrap_or(0);
        let mime = format
            .get("mimeType")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let is_mp4_h264 = mime.contains("video/mp4") && mime.contains("avc1");
        let within_720 = height > 0 && height <= MAX_PREFERRED_HEIGHT;

        let rank = match (is_mp4_h264, within_720) {
            (true, true) => 3,
            (false, true) => 2,
            (true, false) => 1,
            (false, false) => 0,
        };

        let candidate = (rank, height, bitrate, url);
        if best.is_none_or(|cur| (candidate.0, candidate.1, candidate.2) > (cur.0, cur.1, cur.2)) {
            best = Some(candidate);
        }
    }

    best.map(|(_, _, _, url)| url.to_string())
}

fn has_widevine_drm(value: &Value) -> bool {
    value
        .get("drmFamilies")
        .and_then(Value::as_array)
        .is_some_and(|families| {
            families
                .iter()
                .filter_map(Value::as_str)
                .any(|family| family.trim().eq_ignore_ascii_case("WIDEVINE"))
        })
}

fn parse_expire_epoch_sec(url: &str) -> Option<u64> {
    let (_, rest) = url.split_once('?')?;
    let query = rest.split('#').next().unwrap_or(rest);
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == "expire")
            .then(|| value.trim().parse::<u64>().ok())
            .flatten()
    })
}

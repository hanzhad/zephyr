//! Sweet.tv media provider adapter over [`http_port::HostScopedHttp`].

use contracts::provider::{
    DrmScheme, EpgEntry, MediaItem, MediaKind, MediaProvider, ProviderCapabilities, ProviderError,
    ProviderId, ResolvedStream,
};
use http_port::{HostScopedHttp, HttpMethod, HttpRequest, HttpTransport};
use serde::de::DeserializeOwned;
use serde::Deserialize;

/// Canonical provider identifier for Sweet.tv.
pub const PROVIDER_ID: &str = "sweettv";

const ALLOWED_ASSET_HOSTS: &[&str] = &["api.sweet.tv", "*.sweet.tv"];

/// Sweet.tv [`MediaProvider`] backed by an injected [`HostScopedHttp`] transport.
pub struct SweetTvProvider<T: HttpTransport> {
    http: HostScopedHttp<T>,
    base_url: String,
    provider_id: ProviderId,
}

impl<T: HttpTransport> SweetTvProvider<T> {
    /// Creates a new Sweet.tv provider targeting `base_url` through `http`.
    pub fn new(http: HostScopedHttp<T>, base_url: impl Into<String>) -> Self {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        Self {
            http,
            base_url,
            provider_id: ProviderId(PROVIDER_ID.to_string()),
        }
    }

    fn get_json<R: DeserializeOwned>(&self, url: &str, resource: &str) -> Result<R, ProviderError> {
        let request = HttpRequest::new(HttpMethod::Get, url);
        let response = self
            .http
            .send(request)
            .map_err(|err| ProviderError::Network {
                message: err.to_string(),
            })?;

        match response.status {
            200..=299 => serde_json::from_slice(&response.body).map_err(|err| {
                ProviderError::Network {
                    message: format!("invalid JSON response: {err}"),
                }
            }),
            401 | 403 => Err(ProviderError::AuthRequired {
                provider: self.provider_id.clone(),
            }),
            404 => Err(ProviderError::NotFound {
                resource: resource.to_string(),
            }),
            429 => Err(ProviderError::RateLimited {
                retry_after_sec: parse_retry_after(&response.headers),
            }),
            status => Err(ProviderError::Network {
                message: format!("unexpected HTTP status {status}"),
            }),
        }
    }
}

impl<T: HttpTransport> MediaProvider for SweetTvProvider<T> {
    fn provider_id(&self) -> &ProviderId {
        &self.provider_id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_live: true,
            supports_vod: true,
            supports_epg: true,
            allowed_asset_hosts: ALLOWED_ASSET_HOSTS
                .iter()
                .map(|host| (*host).to_string())
                .collect(),
            supported_drm: vec![DrmScheme::None],
        }
    }

    fn fetch_catalog(&self, scope: &str) -> Result<Vec<MediaItem>, ProviderError> {
        let url = format!("{}/v1/catalog?scope={scope}", self.base_url);
        let payload: CatalogResponse = self.get_json(&url, &format!("catalog:{scope}"))?;

        Ok(payload
            .items
            .into_iter()
            .map(|item| MediaItem {
                id: item.id,
                provider: self.provider_id.clone(),
                kind: item.kind.into(),
                title: item.title,
                category: item.category,
                poster_asset: None,
                duration_sec: item.duration_sec,
                drm_scheme: item.drm_scheme.into(),
            })
            .collect())
    }

    fn fetch_epg(&self, channel_id: &str, day_utc: &str) -> Result<Vec<EpgEntry>, ProviderError> {
        let url = format!(
            "{}/v1/epg?channel_id={channel_id}&day={day_utc}",
            self.base_url
        );
        let payload: EpgResponse = self.get_json(&url, &format!("epg:{channel_id}:{day_utc}"))?;

        Ok(payload
            .entries
            .into_iter()
            .map(|entry| EpgEntry {
                channel_id: entry.channel_id,
                title: entry.title,
                start_epoch_sec: entry.start_epoch_sec,
                end_epoch_sec: entry.end_epoch_sec,
                description: entry.description,
            })
            .collect())
    }

    fn resolve_stream(&self, media_id: &str) -> Result<ResolvedStream, ProviderError> {
        let url = format!("{}/v1/stream/{media_id}", self.base_url);
        let payload: StreamResponse = self.get_json(&url, &format!("stream:{media_id}"))?;
        let drm_scheme: DrmScheme = payload.drm_scheme.into();

        if drm_scheme != DrmScheme::None {
            return Err(ProviderError::DrmUnsupported { scheme: drm_scheme });
        }

        Ok(ResolvedStream {
            media_id: payload.media_id,
            uri: payload.uri,
            drm_scheme,
            expires_at_epoch_sec: payload.expires_at_epoch_sec,
            is_live: payload.is_live,
        })
    }
}

fn parse_retry_after(headers: &[(String, String)]) -> Option<u64> {
    headers.iter().find_map(|(name, value)| {
        if name.eq_ignore_ascii_case("retry-after") {
            value.trim().parse::<u64>().ok()
        } else {
            None
        }
    })
}

#[derive(Deserialize)]
struct CatalogResponse {
    items: Vec<CatalogItemWire>,
}

#[derive(Deserialize)]
struct CatalogItemWire {
    id: String,
    kind: MediaKindWire,
    title: String,
    category: Option<String>,
    duration_sec: Option<u64>,
    drm_scheme: DrmSchemeWire,
}

#[derive(Deserialize)]
struct EpgResponse {
    entries: Vec<EpgEntryWire>,
}

#[derive(Deserialize)]
struct EpgEntryWire {
    channel_id: String,
    title: String,
    start_epoch_sec: u64,
    end_epoch_sec: u64,
    description: Option<String>,
}

#[derive(Deserialize)]
struct StreamResponse {
    media_id: String,
    uri: String,
    drm_scheme: DrmSchemeWire,
    expires_at_epoch_sec: Option<u64>,
    is_live: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum MediaKindWire {
    LiveChannel,
    Movie,
    Series,
    Episode,
}

impl From<MediaKindWire> for MediaKind {
    fn from(value: MediaKindWire) -> Self {
        match value {
            MediaKindWire::LiveChannel => Self::LiveChannel,
            MediaKindWire::Movie => Self::Movie,
            MediaKindWire::Series => Self::Series,
            MediaKindWire::Episode => Self::Episode,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum DrmSchemeWire {
    None,
    Widevine,
    PlayReady,
    FairPlay,
}

impl From<DrmSchemeWire> for DrmScheme {
    fn from(value: DrmSchemeWire) -> Self {
        match value {
            DrmSchemeWire::None => Self::None,
            DrmSchemeWire::Widevine => Self::Widevine,
            DrmSchemeWire::PlayReady => Self::PlayReady,
            DrmSchemeWire::FairPlay => Self::FairPlay,
        }
    }
}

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
        let encoded_scope = encode_uri_component(scope);
        let url = format!("{}/v1/catalog?scope={encoded_scope}", self.base_url);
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
        let encoded_channel_id = encode_uri_component(channel_id);
        let encoded_day = encode_uri_component(day_utc);
        let url = format!(
            "{}/v1/epg?channel_id={encoded_channel_id}&day={encoded_day}",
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
        if media_id == "." || media_id == ".." {
            return Err(ProviderError::NotFound {
                resource: format!("stream:{media_id}"),
            });
        }
        let encoded_media_id = encode_uri_component(media_id);
        let url = format!("{}/v1/stream/{encoded_media_id}", self.base_url);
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

fn encode_uri_component(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(s.len());
    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push(HEX[(byte >> 4) as usize] as char);
            encoded.push(HEX[(byte & 0x0F) as usize] as char);
        }
    }
    encoded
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

#[cfg(test)]
mod tests {
    use super::*;
    use http_port::fake::FakeHttpTransport;
    use http_port::{HostPolicy, HttpResponse};

    fn make_test_provider() -> (SweetTvProvider<FakeHttpTransport>, FakeHttpTransport) {
        let transport = FakeHttpTransport::new();
        let policy = HostPolicy::from_allowed_hosts(["api.sweet.tv"]);
        let http = HostScopedHttp::new(transport.clone(), policy);
        (SweetTvProvider::new(http, "https://api.sweet.tv"), transport)
    }

    #[test]
    fn encode_uri_component_encodes_reserved_and_utf8_bytes() {
        assert_eq!(encode_uri_component("AZaz09-_.~"), "AZaz09-_.~");
        assert_eq!(encode_uri_component("a&b=c#d/e?f g"), "a%26b%3Dc%23d%2Fe%3Ff%20g");
        assert_eq!(encode_uri_component("é"), "%C3%A9");
    }

    #[test]
    fn fetch_catalog_percent_encodes_scope() {
        let (provider, transport) = make_test_provider();
        transport.push_response(Ok(HttpResponse::new(200, br#"{"items":[]}"#.to_vec())));

        let _ = provider.fetch_catalog("all&extra=1").expect("catalog ok");

        let recorded = transport.recorded();
        assert_eq!(recorded.len(), 1);
        assert_eq!(
            recorded[0].url,
            "https://api.sweet.tv/v1/catalog?scope=all%26extra%3D1"
        );
    }

    #[test]
    fn fetch_epg_percent_encodes_channel_and_day() {
        let (provider, transport) = make_test_provider();
        transport.push_response(Ok(HttpResponse::new(200, br#"{"entries":[]}"#.to_vec())));

        let _ = provider
            .fetch_epg("stv-live-1&day=1999-01-01#", "2026-01-01")
            .expect("epg ok");

        let recorded = transport.recorded();
        assert_eq!(recorded.len(), 1);
        assert_eq!(
            recorded[0].url,
            "https://api.sweet.tv/v1/epg?channel_id=stv-live-1%26day%3D1999-01-01%23&day=2026-01-01"
        );
    }

    #[test]
    fn resolve_stream_percent_encodes_media_id() {
        let (provider, transport) = make_test_provider();
        transport.push_response(Ok(HttpResponse::new(
            200,
            br#"{"media_id":"x","uri":"https://api.sweet.tv/s","drm_scheme":"none","expires_at_epoch_sec":null,"is_live":false}"#.to_vec(),
        )));

        let _ = provider
            .resolve_stream("../catalog?scope=all")
            .expect("stream ok");

        let recorded = transport.recorded();
        assert_eq!(recorded.len(), 1);
        assert_eq!(
            recorded[0].url,
            "https://api.sweet.tv/v1/stream/..%2Fcatalog%3Fscope%3Dall"
        );
    }

    #[test]
    fn resolve_stream_rejects_dot_segments_without_request() {
        let (provider, transport) = make_test_provider();

        assert!(provider.resolve_stream(".").is_err());
        assert!(provider.resolve_stream("..").is_err());
        assert_eq!(transport.request_count(), 0);
    }
}

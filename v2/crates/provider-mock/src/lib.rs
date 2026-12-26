//! Deterministic in-memory mock implementation of [`contracts::provider::MediaProvider`].

use contracts::provider::{
    DrmScheme, EpgEntry, MediaItem, MediaKind, MediaProvider, ProviderCapabilities, ProviderError,
    ProviderId, ResolvedStream,
};
use http_port::fake::FakeHttpTransport;

const DEFAULT_PROVIDER_ID: &str = "mock";
const DEFAULT_ASSET_HOST: &str = "assets.mock.test";
const DEFAULT_STREAM_HOST: &str = "stream.mock.test";
const DEFAULT_DAY_START_EPOCH: u64 = 1_767_225_600; // 2026-01-01T00:00:00Z
const DEFAULT_EXPIRY_EPOCH: u64 = 1_767_312_000; // 2026-01-02T00:00:00Z

/// Offline, deterministic mock media provider backed by an in-memory fixture.
#[derive(Clone)]
pub struct MockProvider {
    id: ProviderId,
    capabilities: ProviderCapabilities,
    items: Vec<MediaItem>,
    epg: Vec<EpgEntry>,
    transport: FakeHttpTransport,
}

impl MockProvider {
    /// Constructs a `MockProvider` seeded with the default deterministic fixture.
    pub fn default_fixture() -> Self {
        Self::with_transport(FakeHttpTransport::new())
    }

    /// Constructs a `MockProvider` using the caller-provided [`FakeHttpTransport`].
    pub fn with_transport(transport: FakeHttpTransport) -> Self {
        let id = ProviderId(DEFAULT_PROVIDER_ID.to_string());
        let capabilities = ProviderCapabilities {
            supports_live: true,
            supports_vod: true,
            supports_epg: true,
            allowed_asset_hosts: vec![DEFAULT_ASSET_HOST.to_string()],
            supported_drm: vec![DrmScheme::None],
        };
        let items = vec![
            MediaItem {
                id: "mock-live-1".to_string(),
                provider: id.clone(),
                kind: MediaKind::LiveChannel,
                title: "Zephyr News HD".to_string(),
                category: Some("News".to_string()),
                poster_asset: None,
                duration_sec: None,
                drm_scheme: DrmScheme::None,
            },
            MediaItem {
                id: "mock-live-2".to_string(),
                provider: id.clone(),
                kind: MediaKind::LiveChannel,
                title: "Cinema Plus".to_string(),
                category: Some("Movies".to_string()),
                poster_asset: None,
                duration_sec: None,
                drm_scheme: DrmScheme::Widevine,
            },
            MediaItem {
                id: "mock-movie-1".to_string(),
                provider: id.clone(),
                kind: MediaKind::Movie,
                title: "Open Horizons".to_string(),
                category: Some("Documentary".to_string()),
                poster_asset: None,
                duration_sec: Some(5400),
                drm_scheme: DrmScheme::None,
            },
            MediaItem {
                id: "mock-movie-2".to_string(),
                provider: id.clone(),
                kind: MediaKind::Movie,
                title: "Encrypted Odyssey".to_string(),
                category: Some("Sci-Fi".to_string()),
                poster_asset: None,
                duration_sec: Some(6600),
                drm_scheme: DrmScheme::Widevine,
            },
        ];
        let epg = vec![
            EpgEntry {
                channel_id: "mock-live-1".to_string(),
                title: "Morning Brief".to_string(),
                start_epoch_sec: DEFAULT_DAY_START_EPOCH,
                end_epoch_sec: DEFAULT_DAY_START_EPOCH + 3600,
                description: Some("Hourly headlines and weather.".to_string()),
            },
            EpgEntry {
                channel_id: "mock-live-1".to_string(),
                title: "World Report".to_string(),
                start_epoch_sec: DEFAULT_DAY_START_EPOCH + 3600,
                end_epoch_sec: DEFAULT_DAY_START_EPOCH + 7200,
                description: Some("Global news coverage.".to_string()),
            },
            EpgEntry {
                channel_id: "mock-live-2".to_string(),
                title: "Midnight Feature".to_string(),
                start_epoch_sec: DEFAULT_DAY_START_EPOCH,
                end_epoch_sec: DEFAULT_DAY_START_EPOCH + 7200,
                description: Some("Late night cinema showcase.".to_string()),
            },
        ];
        Self {
            id,
            capabilities,
            items,
            epg,
            transport,
        }
    }

    /// Returns a reference to the underlying fake HTTP transport.
    pub fn transport(&self) -> &FakeHttpTransport {
        &self.transport
    }
}

impl MediaProvider for MockProvider {
    fn provider_id(&self) -> &ProviderId {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities.clone()
    }

    fn fetch_catalog(&self, scope: &str) -> Result<Vec<MediaItem>, ProviderError> {
        let normalized = scope.trim().to_ascii_lowercase();
        let filtered = match normalized.as_str() {
            "" | "all" => self.items.clone(),
            "live" => self
                .items
                .iter()
                .filter(|item| item.kind == MediaKind::LiveChannel)
                .cloned()
                .collect(),
            "vod" | "movie" | "movies" => self
                .items
                .iter()
                .filter(|item| item.kind == MediaKind::Movie)
                .cloned()
                .collect(),
            "series" => self
                .items
                .iter()
                .filter(|item| item.kind == MediaKind::Series)
                .cloned()
                .collect(),
            "episode" | "episodes" => self
                .items
                .iter()
                .filter(|item| item.kind == MediaKind::Episode)
                .cloned()
                .collect(),
            other => self
                .items
                .iter()
                .filter(|item| {
                    item.category
                        .as_deref()
                        .is_some_and(|cat| cat.eq_ignore_ascii_case(other))
                })
                .cloned()
                .collect(),
        };
        Ok(filtered)
    }

    fn fetch_epg(&self, channel_id: &str, _day_utc: &str) -> Result<Vec<EpgEntry>, ProviderError> {
        let entries: Vec<EpgEntry> = self
            .epg
            .iter()
            .filter(|entry| entry.channel_id == channel_id)
            .cloned()
            .collect();
        if entries.is_empty() {
            Err(ProviderError::NotFound {
                resource: channel_id.to_string(),
            })
        } else {
            Ok(entries)
        }
    }

    fn resolve_stream(&self, media_id: &str) -> Result<ResolvedStream, ProviderError> {
        let Some(item) = self.items.iter().find(|item| item.id == media_id) else {
            return Err(ProviderError::NotFound {
                resource: media_id.to_string(),
            });
        };
        if item.drm_scheme != DrmScheme::None {
            return Err(ProviderError::DrmUnsupported {
                scheme: item.drm_scheme,
            });
        }
        Ok(ResolvedStream {
            media_id: item.id.clone(),
            uri: format!("https://{DEFAULT_STREAM_HOST}/{}.m3u8", item.id),
            drm_scheme: DrmScheme::None,
            expires_at_epoch_sec: Some(DEFAULT_EXPIRY_EPOCH),
            is_live: item.kind == MediaKind::LiveChannel,
        })
    }
}

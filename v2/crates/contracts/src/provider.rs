//! Media provider, catalog item, stream resolution, and EPG contracts.

use serde::{Deserialize, Serialize};

use crate::common::AssetId;

/// Canonical identifier for a media provider plugin.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProviderId(pub String);

/// Kind of media item returned by a provider catalog.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MediaKind {
    LiveChannel,
    Movie,
    Series,
    Episode,
}

/// DRM protection scheme advertised by a provider or media stream.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DrmScheme {
    None,
    Widevine,
    PlayReady,
    FairPlay,
}

/// Static capabilities and host allowlist exposed by a media provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCapabilities {
    pub supports_live: bool,
    pub supports_vod: bool,
    pub supports_epg: bool,
    pub allowed_asset_hosts: Vec<String>,
    pub supported_drm: Vec<DrmScheme>,
}

/// Catalog entry describing a playable channel, movie, series, or episode.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: String,
    pub provider: ProviderId,
    pub kind: MediaKind,
    pub title: String,
    pub category: Option<String>,
    pub poster_asset: Option<AssetId>,
    pub duration_sec: Option<u64>,
    pub drm_scheme: DrmScheme,
}

/// Resolved playback stream descriptor returned by a provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedStream {
    pub media_id: String,
    pub uri: String,
    pub drm_scheme: DrmScheme,
    pub expires_at_epoch_sec: Option<u64>,
    pub is_live: bool,
}

/// Electronic program guide entry for a live channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpgEntry {
    pub channel_id: String,
    pub title: String,
    pub start_epoch_sec: u64,
    pub end_epoch_sec: u64,
    pub description: Option<String>,
}

/// Errors returned by [MediaProvider] operations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderError {
    DrmUnsupported { scheme: DrmScheme },
    AuthRequired { provider: ProviderId },
    VaultLocked { provider: ProviderId },
    RateLimited { retry_after_sec: Option<u64> },
    Network { message: String },
    NotFound { resource: String },
}

/// Pure boundary implemented by media provider adapters.
pub trait MediaProvider: Send + Sync {
    fn provider_id(&self) -> &ProviderId;

    fn capabilities(&self) -> ProviderCapabilities;

    fn fetch_catalog(&self, scope: &str) -> Result<Vec<MediaItem>, ProviderError>;

    fn fetch_epg(&self, channel_id: &str, day_utc: &str) -> Result<Vec<EpgEntry>, ProviderError>;

    fn resolve_stream(&self, media_id: &str) -> Result<ResolvedStream, ProviderError>;
}

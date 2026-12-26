//! Data storage, atomic catalog ingest, secret vault, and asset store contracts.

use std::fmt;

use bytes::Bytes;
use serde::{Deserialize, Serialize, Serializer};

use crate::common::{AssetId, AssetVariant, DeviceId};
use crate::provider::{EpgEntry, MediaItem, ProviderId};

/// Errors returned by data layer ports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataError {
    VaultLocked,
    Storage { message: String },
    NotFound { resource: String },
    BatchRejected { reason: String },
    AllowlistBlocked { host: String },
}

/// Cache freshness metadata attached to ingested batches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreshnessMeta {
    pub fetched_at_epoch_sec: u64,
    pub ttl_sec: u64,
    pub etag: Option<String>,
}

/// Receipt describing an atomically committed catalog or EPG batch.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchCommitReceipt {
    pub applied_count: usize,
    pub tombstoned_count: usize,
    pub revision: u64,
}

/// Persisted playback position for a media item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchProgress {
    pub media_id: String,
    pub position_sec: u64,
    pub duration_sec: Option<u64>,
    pub updated_at_epoch_sec: u64,
}

/// Secret wrapper that redacts its value in both [fmt::Debug] and [Serialize].
#[derive(Clone, PartialEq, Eq)]
pub struct SecretValue(String);

impl SecretValue {
    /// Wraps a raw secret string.
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    /// Exposes the raw secret value for authorized callers.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue([REDACTED])")
    }
}

impl Serialize for SecretValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str("[REDACTED]")
    }
}

/// Port for atomic catalog and EPG batch ingestion.
pub trait CatalogIngestPort: Send + Sync {
    fn commit_catalog_batch(
        &self,
        provider: &ProviderId,
        scope: &str,
        batch: Vec<MediaItem>,
        freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError>;

    fn commit_epg_batch(
        &self,
        provider: &ProviderId,
        day_utc: &str,
        batch: Vec<EpgEntry>,
        freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError>;
}

/// Port for persisted user watch progress and audio device preference.
pub trait UserStatePort: Send + Sync {
    fn upsert_watch_progress(&self, progress: WatchProgress, flush: bool) -> Result<(), DataError>;

    fn get_watch_progress(&self, media_id: &str) -> Result<Option<WatchProgress>, DataError>;

    fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError>;

    fn set_preferred_audio_device(&self, device_id: Option<DeviceId>) -> Result<(), DataError>;
}

/// Port for scoped secret storage isolated by provider/namespace.
pub trait ScopedSecretVault: Send + Sync {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError>;

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError>;

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError>;
}

/// Read-only port for fetching cached visual asset bytes.
pub trait AssetLookupPort: Send + Sync {
    fn lookup_asset(&self, id: &AssetId, variant: AssetVariant) -> Result<Option<Bytes>, DataError>;
}

/// Write port for storing cached visual asset bytes.
pub trait AssetWritePort: Send + Sync {
    fn store_asset(
        &self,
        id: &AssetId,
        variant: AssetVariant,
        bytes: Bytes,
    ) -> Result<(), DataError>;
}

/// Decoded RGBA8 pixel buffer for a cached visual asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedRgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Bytes,
}

/// Request descriptor for prefetching a visual asset variant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetPrefetchReq {
    pub id: AssetId,
    pub variant: AssetVariant,
    pub url: String,
}

/// Read-only port for fetching decoded RGBA pixel buffers for visual assets.
pub trait AssetPixelReadPort: Send + Sync {
    fn read_decoded_rgba(
        &self,
        id: &AssetId,
        variant: AssetVariant,
    ) -> Result<Option<DecodedRgba>, DataError>;
}

/// Control port for triggering asset prefetch requests.
pub trait AssetControlPort: Send + Sync {
    fn prefetch_assets(&self, requests: &[AssetPrefetchReq]) -> Result<(), DataError>;
}

/// Sink for registering source URLs associated with asset identifiers and variants.
pub trait AssetManifestSink: Send + Sync {
    fn register_url(&self, id: &AssetId, variant: AssetVariant, url: &str);
}

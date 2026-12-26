use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use asset_pipeline::AssetPipeline;
use blob_cache::{BlobStorePort, MemBlobCache};
use bytes::Bytes;
use catalog::{CatalogReadPort, MemCatalog};
use contracts::common::{AssetId, AssetVariant, DeviceId};
use contracts::data::{
    AssetLookupPort, BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta,
    ScopedSecretVault, SecretValue, UserStatePort, WatchProgress,
};
use contracts::provider::{DrmScheme, EpgEntry, MediaItem, MediaKind, ProviderId};
use data_bundle::DataBundle;
use imgdec::StubImageDecoder;
use search::MemSearchIndex;
use userstate::MemUserState;
use vault::MemVault;

const ALLOWED_SCOPE_A: &str = "provider-alpha";
const ALLOWED_SCOPE_B: &str = "provider-beta";
const DISALLOWED_SCOPE: &str = "provider-evil";

struct PipelineAssetAdapter {
    pipeline: Mutex<AssetPipeline<MemBlobCache, StubImageDecoder>>,
}

impl PipelineAssetAdapter {
    fn new(ram_max_bytes: usize, width: u32, height: u32) -> Self {
        let blob_store = MemBlobCache::new(ram_max_bytes * 2);
        let decoder = StubImageDecoder::new(width, height);
        Self {
            pipeline: Mutex::new(AssetPipeline::new(
                blob_store,
                decoder,
                ram_max_bytes,
                width,
                height,
            )),
        }
    }

    fn seed_blob(&self, id: &AssetId, variant: AssetVariant, encoded: &[u8]) {
        let key = asset_key(id, variant);
        let mut guard = self.pipeline.lock().expect("pipeline mutex");
        guard
            .blob_store_mut()
            .put(&key, encoded.to_vec())
            .expect("seed blob must fit in cache");
    }
}

fn asset_key(id: &AssetId, variant: AssetVariant) -> String {
    format!("{}:{variant:?}", id.0)
}

impl AssetLookupPort for PipelineAssetAdapter {
    fn lookup_asset(
        &self,
        id: &AssetId,
        variant: AssetVariant,
    ) -> Result<Option<Bytes>, DataError> {
        let key = asset_key(id, variant);
        let mut guard = self.pipeline.lock().map_err(|_| DataError::Storage {
            message: "asset pipeline lock poisoned".to_owned(),
        })?;
        match guard.get_or_decode(&key) {
            Ok(decoded) => Ok(Some(Bytes::from(decoded.pixels_rgba8))),
            Err(asset_pipeline::AssetError::NotFound { .. }) => Ok(None),
            Err(err) => Err(DataError::Storage {
                message: err.to_string(),
            }),
        }
    }
}

struct SharedVault {
    inner: Arc<Mutex<MemVault>>,
}

impl SharedVault {
    fn new(inner: Arc<Mutex<MemVault>>) -> Self {
        Self { inner }
    }
}

impl ScopedSecretVault for SharedVault {
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        self.inner
            .lock()
            .map_err(|_| DataError::Storage {
                message: "shared vault lock poisoned".to_owned(),
            })?
            .get_secret(scope, key)
    }

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        self.inner
            .lock()
            .map_err(|_| DataError::Storage {
                message: "shared vault lock poisoned".to_owned(),
            })?
            .put_secret(scope, key, value)
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError> {
        self.inner
            .lock()
            .map_err(|_| DataError::Storage {
                message: "shared vault lock poisoned".to_owned(),
            })?
            .delete_secret(scope, key)
    }
}

struct FailingCatalog {
    error: DataError,
}

impl CatalogIngestPort for FailingCatalog {
    fn commit_catalog_batch(
        &self,
        _provider: &ProviderId,
        _scope: &str,
        _batch: Vec<MediaItem>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        Err(self.error.clone())
    }

    fn commit_epg_batch(
        &self,
        _provider: &ProviderId,
        _day_utc: &str,
        _batch: Vec<EpgEntry>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        Err(self.error.clone())
    }
}

impl CatalogReadPort for FailingCatalog {
    fn list_items(
        &self,
        _provider: &ProviderId,
        _scope: &str,
    ) -> Result<Vec<MediaItem>, DataError> {
        Err(self.error.clone())
    }

    fn get_item(
        &self,
        _provider: &ProviderId,
        _scope: &str,
        _item_id: &str,
    ) -> Result<Option<MediaItem>, DataError> {
        Err(self.error.clone())
    }

    fn find_item_by_id(&self, _item_id: &str) -> Result<Option<MediaItem>, DataError> {
        Err(self.error.clone())
    }

    fn list_epg(
        &self,
        _provider: &ProviderId,
        _channel_id: &str,
        _day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError> {
        Err(self.error.clone())
    }
}

struct FailingUserState {
    error: DataError,
}

impl UserStatePort for FailingUserState {
    fn upsert_watch_progress(
        &self,
        _progress: WatchProgress,
        _flush: bool,
    ) -> Result<(), DataError> {
        Err(self.error.clone())
    }

    fn get_watch_progress(&self, _media_id: &str) -> Result<Option<WatchProgress>, DataError> {
        Err(self.error.clone())
    }

    fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError> {
        Err(self.error.clone())
    }

    fn set_preferred_audio_device(&self, _device_id: Option<DeviceId>) -> Result<(), DataError> {
        Err(self.error.clone())
    }
}

#[derive(Default)]
struct InMemoryAssetMap {
    assets: Mutex<HashMap<(AssetId, AssetVariant), Bytes>>,
}

impl AssetLookupPort for InMemoryAssetMap {
    fn lookup_asset(
        &self,
        id: &AssetId,
        variant: AssetVariant,
    ) -> Result<Option<Bytes>, DataError> {
        let guard = self.assets.lock().map_err(|_| DataError::Storage {
            message: "asset map lock poisoned".to_owned(),
        })?;
        Ok(guard.get(&(id.clone(), variant)).cloned())
    }
}

fn default_freshness() -> FreshnessMeta {
    FreshnessMeta {
        fetched_at_epoch_sec: 1_700_000_000,
        ttl_sec: 300,
        etag: Some("etag-v1".to_owned()),
    }
}

fn sample_item(provider: &ProviderId, id: &str, title: &str, kind: MediaKind) -> MediaItem {
    MediaItem {
        id: id.to_owned(),
        provider: provider.clone(),
        kind,
        title: title.to_owned(),
        category: Some("General".to_owned()),
        poster_asset: Some(AssetId(format!("poster-{id}"))),
        duration_sec: None,
        drm_scheme: DrmScheme::None,
    }
}

fn make_mem_bundle(
    allowed_scopes: &[&str],
) -> DataBundle<MemCatalog, MemUserState, MemVault, PipelineAssetAdapter> {
    DataBundle::new(
        MemCatalog::new(),
        MemUserState::new(),
        MemVault::new(),
        PipelineAssetAdapter::new(64 * 1024, 4, 4),
        MemSearchIndex::new(),
        allowed_scopes.iter().map(|s| (*s).to_owned()),
    )
}

#[test]
fn catalog_ingest_and_read_round_trip_via_contract_harness() {
    let bundle = make_mem_bundle(&[ALLOWED_SCOPE_A]);
    ct_kernel_data::verify_catalog_and_epg_batches(&bundle);

    let provider = ProviderId("contract-test-provider".to_owned());
    let items = bundle
        .list_items(&provider, "default")
        .expect("list_items must succeed");
    assert_eq!(items.len(), 2);

    let chan = bundle
        .get_item(&provider, "default", "chan-1")
        .expect("get_item must succeed")
        .expect("chan-1 must exist");
    assert_eq!(chan.title, "Test Channel 1");

    let epg = bundle
        .list_epg(&provider, "chan-1", "2026-01-01")
        .expect("list_epg must succeed");
    assert_eq!(epg.len(), 2);
}

#[test]
fn catalog_ingest_populates_search_index_with_unicode_matching() {
    let bundle = make_mem_bundle(&[ALLOWED_SCOPE_A]);
    let provider = ProviderId(ALLOWED_SCOPE_A.to_owned());

    let batch = vec![
        sample_item(
            &provider,
            "ua-news",
            "Київські Новини",
            MediaKind::LiveChannel,
        ),
        sample_item(&provider, "sci-fi", "Star Horizon", MediaKind::Movie),
    ];

    bundle
        .commit_catalog_batch(&provider, "default", batch, default_freshness())
        .expect("commit_catalog_batch must succeed");

    let ua_hits = bundle.search("київські новини", 5).expect("unicode search must succeed");
    assert_eq!(ua_hits.len(), 1);
    assert_eq!(ua_hits[0].id, "ua-news");

    let prefix_hits = bundle.search("star", 5).expect("prefix search must succeed");
    assert_eq!(prefix_hits.len(), 1);
    assert_eq!(prefix_hits[0].id, "sci-fi");

    // Re-ingest without ua-news must remove the stale entry from search.
    let updated_batch = vec![sample_item(
        &provider,
        "sci-fi",
        "Star Horizon Remastered",
        MediaKind::Movie,
    )];
    let receipt = bundle
        .commit_catalog_batch(&provider, "default", updated_batch, default_freshness())
        .expect("re-ingest must succeed");
    assert_eq!(receipt.tombstoned_count, 1);

    assert!(
        bundle
            .search("київські", 5)
            .expect("search after tombstone must succeed")
            .is_empty(),
        "tombstoned item must not remain searchable"
    );
    let updated_hits = bundle
        .search("remastered", 5)
        .expect("updated search must succeed");
    assert_eq!(updated_hits.len(), 1);
    assert_eq!(updated_hits[0].id, "sci-fi");
}

#[test]
fn user_state_persistence_round_trips_via_contract_harness() {
    let bundle = make_mem_bundle(&[ALLOWED_SCOPE_A]);
    ct_kernel_data::verify_user_state_progress_and_audio_pref(&bundle);
}

#[test]
fn vault_enforces_scope_allowlist_and_isolates_allowed_scopes() {
    let bundle = make_mem_bundle(&[ALLOWED_SCOPE_A, ALLOWED_SCOPE_B]);
    const KEY: &str = "api-token";
    const RAW: &str = "super-secret-value-98765";

    bundle
        .put_secret(ALLOWED_SCOPE_A, KEY, SecretValue::new(RAW))
        .expect("allowed scope A put_secret must succeed");

    let fetched = bundle
        .get_secret(ALLOWED_SCOPE_A, KEY)
        .expect("allowed scope A get_secret must succeed")
        .expect("secret must exist in scope A");
    assert_eq!(fetched.expose(), RAW);
    let debug = format!("{fetched:?}");
    assert!(debug.contains("[REDACTED]") && !debug.contains(RAW));

    let cross_scope = bundle
        .get_secret(ALLOWED_SCOPE_B, KEY)
        .expect("allowed scope B get_secret must succeed");
    assert_eq!(
        cross_scope, None,
        "allowed scopes must remain isolated from each other"
    );

    // Disallowed scope must be rejected on put, get, and delete.
    assert!(matches!(
        bundle.put_secret(DISALLOWED_SCOPE, KEY, SecretValue::new("x")),
        Err(DataError::AllowlistBlocked { host }) if host == DISALLOWED_SCOPE
    ));
    assert!(matches!(
        bundle.get_secret(DISALLOWED_SCOPE, KEY),
        Err(DataError::AllowlistBlocked { host }) if host == DISALLOWED_SCOPE
    ));
    assert!(matches!(
        bundle.delete_secret(DISALLOWED_SCOPE, KEY),
        Err(DataError::AllowlistBlocked { host }) if host == DISALLOWED_SCOPE
    ));

    bundle
        .delete_secret(ALLOWED_SCOPE_A, KEY)
        .expect("allowed scope A delete_secret must succeed");
    assert_eq!(
        bundle
            .get_secret(ALLOWED_SCOPE_A, KEY)
            .expect("get_secret after delete must succeed"),
        None
    );
}

#[test]
fn vault_locked_error_propagates_cleanly() {
    let vault = Arc::new(Mutex::new(MemVault::new()));
    let bundle = DataBundle::new(
        MemCatalog::new(),
        MemUserState::new(),
        SharedVault::new(Arc::clone(&vault)),
        InMemoryAssetMap::default(),
        MemSearchIndex::new(),
        [ALLOWED_SCOPE_A.to_owned()],
    );

    vault.lock().expect("vault mutex").lock();

    assert_eq!(
        bundle.get_secret(ALLOWED_SCOPE_A, "token"),
        Err(DataError::VaultLocked)
    );
    assert_eq!(
        bundle.put_secret(ALLOWED_SCOPE_A, "token", SecretValue::new("secret")),
        Err(DataError::VaultLocked)
    );
    assert_eq!(
        bundle.delete_secret(ALLOWED_SCOPE_A, "token"),
        Err(DataError::VaultLocked)
    );
}

#[test]
fn asset_lookup_decodes_seeded_blob_and_isolates_variants() {
    let assets = PipelineAssetAdapter::new(64 * 1024, 4, 4);
    let id = AssetId("movie-poster-1".to_owned());
    assets.seed_blob(&id, AssetVariant::Poster, b"fake-png-bytes");

    let bundle = DataBundle::new(
        MemCatalog::new(),
        MemUserState::new(),
        MemVault::new(),
        assets,
        MemSearchIndex::new(),
        [ALLOWED_SCOPE_A.to_owned()],
    );

    let poster = bundle
        .lookup_asset(&id, AssetVariant::Poster)
        .expect("lookup_asset must succeed for seeded poster")
        .expect("seeded poster must be present");
    assert_eq!(poster.len(), 4 * 4 * 4, "expected 4x4 RGBA8 decoded pixels");

    let thumb = bundle
        .lookup_asset(&id, AssetVariant::Thumb)
        .expect("lookup_asset must succeed for unseeded variant");
    assert_eq!(thumb, None, "variants must be isolated");

    let missing = bundle
        .lookup_asset(&AssetId("nonexistent".to_owned()), AssetVariant::Logo)
        .expect("lookup_asset must succeed for missing asset");
    assert_eq!(missing, None);
}

#[test]
fn storage_errors_propagate_cleanly_from_injected_ports() {
    let catalog_err = DataError::BatchRejected {
        reason: "corrupt payload".to_owned(),
    };
    let userstate_err = DataError::Storage {
        message: "disk offline".to_owned(),
    };
    let bundle = DataBundle::new(
        FailingCatalog {
            error: catalog_err.clone(),
        },
        FailingUserState {
            error: userstate_err.clone(),
        },
        MemVault::new(),
        InMemoryAssetMap::default(),
        MemSearchIndex::new(),
        [ALLOWED_SCOPE_A.to_owned()],
    );

    let provider = ProviderId(ALLOWED_SCOPE_A.to_owned());
    assert_eq!(
        bundle.commit_catalog_batch(
            &provider,
            "default",
            vec![sample_item(&provider, "m1", "Title", MediaKind::Movie)],
            default_freshness(),
        ),
        Err(catalog_err.clone())
    );
    assert_eq!(bundle.list_items(&provider, "default"), Err(catalog_err));

    assert_eq!(bundle.get_watch_progress("m1"), Err(userstate_err.clone()));
    assert_eq!(
        bundle.set_preferred_audio_device(Some(DeviceId("hdmi:0".to_owned()))),
        Err(userstate_err)
    );
}

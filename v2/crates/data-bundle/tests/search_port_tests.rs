//! Acceptance tests for D2a: `DataBundle::search` returning `Result<Vec<SearchHit>, DataError>`
//! and propagating errors from injected catalog ports without swallowing them.

use std::collections::HashMap;
use std::sync::Mutex;

use bytes::Bytes;
use catalog::{CatalogReadPort, CatalogSearchPort, MemCatalog};
use contracts::common::{AssetId, AssetVariant, DeviceId};
use contracts::data::{
    AssetLookupPort, BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta,
    UserStatePort, WatchProgress,
};
use contracts::provider::{DrmScheme, EpgEntry, MediaItem, MediaKind, ProviderId};
use data_bundle::DataBundle;
use search::{MemSearchIndex, SearchHit};
use userstate::MemUserState;
use vault::MemVault;

const ALLOWED_SCOPE: &str = "provider-alpha";

struct FailingSearchCatalog {
    error: DataError,
}

impl CatalogIngestPort for FailingSearchCatalog {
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

impl CatalogReadPort for FailingSearchCatalog {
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

impl CatalogSearchPort for FailingSearchCatalog {
    fn search(&self, _query: &str, _limit: usize) -> Result<Vec<SearchHit>, DataError> {
        Err(self.error.clone())
    }
}

#[derive(Default)]
struct EmptyAssets {
    items: Mutex<HashMap<(AssetId, AssetVariant), Bytes>>,
}

impl AssetLookupPort for EmptyAssets {
    fn lookup_asset(
        &self,
        id: &AssetId,
        variant: AssetVariant,
    ) -> Result<Option<Bytes>, DataError> {
        let guard = self.items.lock().map_err(|_| DataError::Storage {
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

struct NoopUserState;

impl UserStatePort for NoopUserState {
    fn upsert_watch_progress(
        &self,
        _progress: WatchProgress,
        _flush: bool,
    ) -> Result<(), DataError> {
        Ok(())
    }

    fn get_watch_progress(&self, _media_id: &str) -> Result<Option<WatchProgress>, DataError> {
        Ok(None)
    }

    fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError> {
        Ok(None)
    }

    fn set_preferred_audio_device(&self, _device_id: Option<DeviceId>) -> Result<(), DataError> {
        Ok(())
    }
}

#[test]
fn data_bundle_search_returns_result_ok_with_matching_hits() {
    let bundle = DataBundle::new(
        MemCatalog::new(),
        MemUserState::new(),
        MemVault::new(),
        EmptyAssets::default(),
        MemSearchIndex::new(),
        [ALLOWED_SCOPE.to_owned()],
    );
    let provider = ProviderId(ALLOWED_SCOPE.to_owned());

    let batch = vec![
        sample_item(&provider, "ua-news", "Київські Новини", MediaKind::LiveChannel),
        sample_item(&provider, "sci-fi", "Star Horizon", MediaKind::Movie),
    ];
    bundle
        .commit_catalog_batch(&provider, "default", batch, default_freshness())
        .expect("commit_catalog_batch must succeed");

    let result: Result<Vec<SearchHit>, DataError> = bundle.search("київські новини", 5);
    let hits = result.expect("DataBundle::search must return Ok for healthy catalog");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "ua-news");
    assert_eq!(hits[0].title, "Київські Новини");
    assert!(hits[0].score > 0);
}

#[test]
fn data_bundle_search_propagates_err_from_failing_catalog_spy() {
    let expected_err = DataError::Storage {
        message: "catalog search backend unavailable".to_owned(),
    };
    let bundle = DataBundle::new(
        FailingSearchCatalog {
            error: expected_err.clone(),
        },
        NoopUserState,
        MemVault::new(),
        EmptyAssets::default(),
        MemSearchIndex::new(),
        [ALLOWED_SCOPE.to_owned()],
    );

    let result: Result<Vec<SearchHit>, DataError> = bundle.search("star", 10);
    assert_eq!(
        result,
        Err(expected_err),
        "DataBundle::search must propagate Err(DataError) and never swallow errors"
    );
}

//! Wave 2 slice D2 acceptance tests verifying `DataBundle::search` delegates
//! to `catalog::CatalogSearchPort`.

use std::sync::{Arc, Mutex};

use bytes::Bytes;
use catalog::{CatalogReadPort, CatalogSearchPort, MemCatalog};
use contracts::common::{AssetId, AssetVariant};
use contracts::data::{
    AssetLookupPort, BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta,
};
use contracts::provider::{DrmScheme, EpgEntry, MediaItem, MediaKind, ProviderId};
use data_bundle::DataBundle;
use search::{MemSearchIndex, SearchHit};
use userstate::MemUserState;
use vault::MemVault;

struct NoopAssets;

impl AssetLookupPort for NoopAssets {
    fn lookup_asset(
        &self,
        _id: &AssetId,
        _variant: AssetVariant,
    ) -> Result<Option<Bytes>, DataError> {
        Ok(None)
    }
}

struct RecordingSearchCatalog {
    calls: Arc<Mutex<Vec<(String, usize)>>>,
    canned_hits: Vec<SearchHit>,
}

impl CatalogIngestPort for RecordingSearchCatalog {
    fn commit_catalog_batch(
        &self,
        _provider: &ProviderId,
        _scope: &str,
        batch: Vec<MediaItem>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        Ok(BatchCommitReceipt {
            applied_count: batch.len(),
            tombstoned_count: 0,
            revision: 1,
        })
    }

    fn commit_epg_batch(
        &self,
        _provider: &ProviderId,
        _day_utc: &str,
        batch: Vec<EpgEntry>,
        _freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        Ok(BatchCommitReceipt {
            applied_count: batch.len(),
            tombstoned_count: 0,
            revision: 1,
        })
    }
}

impl CatalogReadPort for RecordingSearchCatalog {
    fn list_items(
        &self,
        _provider: &ProviderId,
        _scope: &str,
    ) -> Result<Vec<MediaItem>, DataError> {
        Ok(Vec::new())
    }

    fn get_item(
        &self,
        _provider: &ProviderId,
        _scope: &str,
        _item_id: &str,
    ) -> Result<Option<MediaItem>, DataError> {
        Ok(None)
    }

    fn find_item_by_id(&self, _item_id: &str) -> Result<Option<MediaItem>, DataError> {
        Ok(None)
    }

    fn list_epg(
        &self,
        _provider: &ProviderId,
        _channel_id: &str,
        _day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError> {
        Ok(Vec::new())
    }
}

impl CatalogSearchPort for RecordingSearchCatalog {
    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
        self.calls
            .lock()
            .expect("recording mutex")
            .push((query.to_owned(), limit));
        Ok(self.canned_hits.clone())
    }
}

fn freshness() -> FreshnessMeta {
    FreshnessMeta {
        fetched_at_epoch_sec: 1_700_000_000,
        ttl_sec: 300,
        etag: None,
    }
}

fn sample_item(provider: &ProviderId, id: &str, title: &str) -> MediaItem {
    MediaItem {
        id: id.to_owned(),
        provider: provider.clone(),
        kind: MediaKind::Movie,
        title: title.to_owned(),
        category: None,
        poster_asset: None,
        duration_sec: Some(3_600),
        drm_scheme: DrmScheme::None,
    }
}

#[test]
fn data_bundle_search_delegates_to_catalog_search_port() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let canned = vec![SearchHit {
        id: "delegated-42".to_owned(),
        title: "Delegated Hit".to_owned(),
        score: 999,
    }];
    let catalog = RecordingSearchCatalog {
        calls: Arc::clone(&calls),
        canned_hits: canned.clone(),
    };

    let bundle = DataBundle::new(
        catalog,
        MemUserState::new(),
        MemVault::new(),
        NoopAssets,
        MemSearchIndex::new(),
        Vec::<String>::new(),
    );

    let hits = bundle.search("київ", 7);
    assert_eq!(hits, canned);
    assert_eq!(
        *calls.lock().expect("recording mutex"),
        vec![("київ".to_owned(), 7)]
    );
}

#[test]
fn data_bundle_search_with_mem_catalog_returns_committed_ukrainian_items() {
    let bundle = DataBundle::new(
        MemCatalog::new(),
        MemUserState::new(),
        MemVault::new(),
        NoopAssets,
        MemSearchIndex::new(),
        Vec::<String>::new(),
    );
    let provider = ProviderId("provider-ua".to_owned());

    let kyiv = sample_item(&provider, "ua-kyiv", "Київ вечірній");
    let yizhak = sample_item(&provider, "ua-yizhak", "Їжачок і єнот");
    let gazda = sample_item(&provider, "ua-gazda", "Ґазда у місті");
    let yolka = sample_item(&provider, "ru-yolka", "Ёлка зелёная");

    bundle
        .commit_catalog_batch(
            &provider,
            "vod",
            vec![kyiv, yizhak.clone(), gazda, yolka],
            freshness(),
        )
        .expect("commit batch");

    let kyiv_hits = bundle.search("київ", 5);
    assert_eq!(kyiv_hits.len(), 1);
    assert_eq!(kyiv_hits[0].id, "ua-kyiv");

    let yi_hits = bundle.search("їжачок", 5);
    assert_eq!(yi_hits.len(), 1);
    assert_eq!(yi_hits[0].id, "ua-yizhak");

    bundle
        .commit_catalog_batch(&provider, "vod", vec![yizhak], freshness())
        .expect("tombstone batch");
    assert!(bundle.search("київ", 5).is_empty());
    assert_eq!(bundle.search("їжачок", 5).len(), 1);
}

//! Regression tests for PR #141 review findings on `catalog-sqlite`.

use catalog::{CatalogReadPort, CatalogSearchPort, MemCatalog};
use catalog_sqlite::SqliteCatalogStore;
use contracts::common::AssetId;
use contracts::data::{CatalogIngestPort, FreshnessMeta};
use contracts::provider::{DrmScheme, MediaItem, MediaKind, ProviderId};

fn freshness(etag: &str) -> FreshnessMeta {
    FreshnessMeta {
        fetched_at_epoch_sec: 1_700_000_000,
        ttl_sec: 300,
        etag: Some(etag.to_owned()),
    }
}

fn item(provider: &ProviderId, id: &str, title: &str) -> MediaItem {
    MediaItem {
        id: id.to_owned(),
        provider: provider.clone(),
        kind: MediaKind::LiveChannel,
        title: title.to_owned(),
        category: Some("General".to_owned()),
        poster_asset: Some(AssetId(format!("asset-{id}"))),
        duration_sec: None,
        drm_scheme: DrmScheme::None,
    }
}

#[test]
fn mem_and_sqlite_search_have_parity_on_phrase_substring_and_scores() {
    let mem = MemCatalog::new();
    let sqlite = SqliteCatalogStore::open_in_memory().expect("open_in_memory");
    let p = ProviderId("provider-main".to_owned());

    let batch = vec![
        item(&p, "news-1", "News One"),
        item(&p, "news-2", "News Two"),
        item(&p, "ua-kyiv", "Київ вечірній"),
        item(&p, "alt-kyiv", "Киев вечерний"),
    ];

    mem.commit_catalog_batch(&p, "live", batch.clone(), freshness("v1"))
        .expect("commit mem");
    sqlite
        .commit_catalog_batch(&p, "live", batch, freshness("v1"))
        .expect("commit sqlite");

    for query in ["ews", "one news", "Київ ве", "news one", "one"] {
        let mem_hits = CatalogSearchPort::search(&mem, query, 10).expect("mem search");
        let sql_hits = CatalogSearchPort::search(&sqlite, query, 10).expect("sqlite search");
        assert_eq!(
            mem_hits, sql_hits,
            "search parity mismatch for query {query:?}"
        );
    }

    let ews_hits = CatalogSearchPort::search(&sqlite, "ews", 10).expect("ews");
    assert_eq!(ews_hits.len(), 2);
    assert_eq!(ews_hits[0].id, "news-1");
    assert_eq!(ews_hits[1].id, "news-2");

    let reversed_hits = CatalogSearchPort::search(&sqlite, "one news", 10).expect("one news");
    assert!(reversed_hits.is_empty());

    let kyiv_hits = CatalogSearchPort::search(&sqlite, "Київ ве", 10).expect("Київ ве");
    assert_eq!(kyiv_hits.len(), 1);
    assert_eq!(kyiv_hits[0].id, "ua-kyiv");
}

#[test]
fn mem_and_sqlite_find_item_by_id_agree_on_duplicate_ids() {
    let mem = MemCatalog::new();
    let sqlite = SqliteCatalogStore::open_in_memory().expect("open_in_memory");
    let a = ProviderId("a".to_owned());
    let b = ProviderId("b".to_owned());

    let dup_b = item(&b, "dup", "From B");
    let dup_a = item(&a, "dup", "From A");

    for store in [&mem as &dyn CatalogIngestPort, &sqlite as &dyn CatalogIngestPort] {
        store
            .commit_catalog_batch(&b, "live", vec![dup_b.clone()], freshness("b"))
            .expect("commit b");
        store
            .commit_catalog_batch(&a, "live", vec![dup_a.clone()], freshness("a"))
            .expect("commit a");
    }

    assert_eq!(mem.find_item_by_id("dup").unwrap(), Some(dup_a.clone()));
    assert_eq!(sqlite.find_item_by_id("dup").unwrap(), Some(dup_a));
}

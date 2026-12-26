//! Acceptance tests for D2a: `CatalogSearchPort` and `CatalogReadPort::find_item_by_id`.

use catalog::{CatalogReadPort, CatalogSearchPort, MemCatalog};
use contracts::common::AssetId;
use contracts::data::{CatalogIngestPort, DataError, FreshnessMeta};
use contracts::provider::{DrmScheme, MediaItem, MediaKind, ProviderId};

fn freshness(etag: &str) -> FreshnessMeta {
    FreshnessMeta {
        fetched_at_epoch_sec: 1_700_000_000,
        ttl_sec: 300,
        etag: Some(etag.to_owned()),
    }
}

fn item(provider: &ProviderId, id: &str, kind: MediaKind, title: &str) -> MediaItem {
    MediaItem {
        id: id.to_owned(),
        provider: provider.clone(),
        kind,
        title: title.to_owned(),
        category: Some("General".to_owned()),
        poster_asset: Some(AssetId(format!("asset-{id}"))),
        duration_sec: match kind {
            MediaKind::LiveChannel => None,
            _ => Some(3_600),
        },
        drm_scheme: DrmScheme::None,
    }
}

fn assert_catalog_search_port<T: CatalogSearchPort + Send + Sync>() {}

#[test]
fn mem_catalog_satisfies_catalog_search_port() {
    assert_catalog_search_port::<MemCatalog>();
}

#[test]
fn catalog_search_returns_result_hits_with_unicode_limit_and_tombstones() {
    let catalog = MemCatalog::new();
    let provider = ProviderId("provider-a".to_owned());

    let empty_hits: Result<Vec<_>, DataError> = catalog.search("star", 10);
    assert!(empty_hits
        .expect("empty catalog search must succeed")
        .is_empty());

    let ua_news = item(&provider, "ua-news", MediaKind::LiveChannel, "Київські Новини");
    let star_horizon = item(&provider, "star-1", MediaKind::Movie, "Star Horizon");
    let star_wars = item(&provider, "star-2", MediaKind::Movie, "Star Wars");

    catalog
        .commit_catalog_batch(
            &provider,
            "default",
            vec![ua_news, star_horizon.clone(), star_wars],
            freshness("v1"),
        )
        .expect("initial catalog commit must succeed");

    let ua_hits = catalog
        .search("київські новини", 5)
        .expect("unicode search must return Ok");
    assert_eq!(ua_hits.len(), 1);
    assert_eq!(ua_hits[0].id, "ua-news");
    assert_eq!(ua_hits[0].title, "Київські Новини");
    assert!(ua_hits[0].score > 0);

    let limited = catalog
        .search("star", 1)
        .expect("limited search must return Ok");
    assert_eq!(limited.len(), 1);

    let all_stars = catalog
        .search("star", 10)
        .expect("search for star must return Ok");
    assert_eq!(all_stars.len(), 2);

    // Re-ingest without ua-news must remove the tombstoned item from search results.
    catalog
        .commit_catalog_batch(
            &provider,
            "default",
            vec![star_horizon],
            freshness("v2"),
        )
        .expect("re-ingest commit must succeed");

    let after_tombstone = catalog
        .search("київські", 5)
        .expect("search after tombstone must return Ok");
    assert!(
        after_tombstone.is_empty(),
        "tombstoned item must not remain searchable"
    );
}

#[test]
fn find_item_by_id_returns_none_when_absent_or_tombstoned() {
    let catalog = MemCatalog::new();
    let provider = ProviderId("provider-a".to_owned());

    let missing: Result<Option<MediaItem>, DataError> = catalog.find_item_by_id("missing-1");
    assert_eq!(missing.expect("find_item_by_id must return Ok"), None);

    let movie = item(&provider, "movie-1", MediaKind::Movie, "Temp Movie");
    catalog
        .commit_catalog_batch(&provider, "default", vec![movie.clone()], freshness("v1"))
        .expect("commit must succeed");

    assert_eq!(
        catalog
            .find_item_by_id("movie-1")
            .expect("find_item_by_id must return Ok"),
        Some(movie)
    );

    catalog
        .commit_catalog_batch(&provider, "default", vec![], freshness("v2"))
        .expect("tombstone commit must succeed");

    assert_eq!(
        catalog
            .find_item_by_id("movie-1")
            .expect("find_item_by_id after tombstone must return Ok"),
        None
    );
}

#[test]
fn find_item_by_id_returns_minimum_provider_then_scope_deterministically() {
    let catalog = MemCatalog::new();
    let provider_z = ProviderId("provider-z".to_owned());
    let provider_a = ProviderId("provider-a".to_owned());

    let z_alpha = item(&provider_z, "shared-1", MediaKind::Movie, "Z Alpha");
    let a_scope_b = item(&provider_a, "shared-1", MediaKind::Movie, "A Scope B");
    let a_scope_a = item(&provider_a, "shared-1", MediaKind::Movie, "A Scope A");

    // Insert in non-sorted order to prove deterministic minimum (provider, scope) selection.
    catalog
        .commit_catalog_batch(&provider_z, "alpha", vec![z_alpha.clone()], freshness("z1"))
        .expect("z alpha commit must succeed");
    catalog
        .commit_catalog_batch(&provider_a, "scope-b", vec![a_scope_b.clone()], freshness("ab1"))
        .expect("a scope-b commit must succeed");
    catalog
        .commit_catalog_batch(&provider_a, "scope-a", vec![a_scope_a.clone()], freshness("aa1"))
        .expect("a scope-a commit must succeed");

    assert_eq!(
        catalog
            .find_item_by_id("shared-1")
            .expect("find_item_by_id must succeed"),
        Some(a_scope_a),
        "must return minimum (provider, scope): (provider-a, scope-a)"
    );

    // Tombstoning (provider-a, scope-a) must advance to (provider-a, scope-b).
    catalog
        .commit_catalog_batch(&provider_a, "scope-a", vec![], freshness("aa2"))
        .expect("tombstone a scope-a must succeed");
    assert_eq!(
        catalog
            .find_item_by_id("shared-1")
            .expect("find_item_by_id must succeed"),
        Some(a_scope_b),
        "must return next minimum (provider, scope): (provider-a, scope-b)"
    );

    // Tombstoning (provider-a, scope-b) must advance to (provider-z, alpha).
    catalog
        .commit_catalog_batch(&provider_a, "scope-b", vec![], freshness("ab2"))
        .expect("tombstone a scope-b must succeed");
    assert_eq!(
        catalog
            .find_item_by_id("shared-1")
            .expect("find_item_by_id must succeed"),
        Some(z_alpha),
        "must return remaining item: (provider-z, alpha)"
    );

    // Tombstoning the last scope must yield None.
    catalog
        .commit_catalog_batch(&provider_z, "alpha", vec![], freshness("z2"))
        .expect("tombstone z alpha must succeed");
    assert_eq!(
        catalog
            .find_item_by_id("shared-1")
            .expect("find_item_by_id must succeed"),
        None
    );
}

//! Acceptance tests for `catalog::CatalogReadPort` and `catalog::MemCatalog`.

use catalog::{CatalogReadPort, MemCatalog};
use contracts::common::AssetId;
use contracts::data::{CatalogIngestPort, FreshnessMeta};
use contracts::provider::{DrmScheme, EpgEntry, MediaItem, MediaKind, ProviderId};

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

fn epg(channel_id: &str, title: &str, start: u64, end: u64) -> EpgEntry {
    EpgEntry {
        channel_id: channel_id.to_owned(),
        title: title.to_owned(),
        start_epoch_sec: start,
        end_epoch_sec: end,
        description: Some(format!("{title} description")),
    }
}

fn assert_catalog_ports<T: CatalogIngestPort + CatalogReadPort + Send + Sync>() {}

#[test]
fn mem_catalog_satisfies_ingest_and_read_ports() {
    assert_catalog_ports::<MemCatalog>();
}

#[test]
fn passes_ct_kernel_data_verify_catalog_and_epg_batches() {
    let catalog = MemCatalog::new();
    ct_kernel_data::verify_catalog_and_epg_batches(&catalog);
}

#[test]
fn catalog_batch_commit_round_trips_list_and_get() {
    let catalog = MemCatalog::new();
    let provider = ProviderId("provider-a".to_owned());

    assert!(catalog.list_items(&provider, "default").unwrap().is_empty());
    assert_eq!(
        catalog.get_item(&provider, "default", "chan-1").unwrap(),
        None
    );

    let chan = item(&provider, "chan-1", MediaKind::LiveChannel, "Channel One");
    let movie = item(&provider, "movie-1", MediaKind::Movie, "Movie One");

    let receipt = catalog
        .commit_catalog_batch(
            &provider,
            "default",
            vec![chan.clone(), movie.clone()],
            freshness("v1"),
        )
        .expect("initial catalog commit must succeed");

    assert_eq!(receipt.applied_count, 2);
    assert_eq!(receipt.tombstoned_count, 0);
    assert!(receipt.revision >= 1);

    let items = catalog.list_items(&provider, "default").unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.contains(&chan));
    assert!(items.contains(&movie));

    assert_eq!(
        catalog.get_item(&provider, "default", "chan-1").unwrap(),
        Some(chan)
    );
    assert_eq!(
        catalog.get_item(&provider, "default", "movie-1").unwrap(),
        Some(movie)
    );
    assert_eq!(
        catalog.get_item(&provider, "default", "missing").unwrap(),
        None
    );
}

#[test]
fn catalog_batch_tombstones_removed_items_and_updates_existing() {
    let catalog = MemCatalog::new();
    let provider = ProviderId("provider-a".to_owned());

    let r1 = catalog
        .commit_catalog_batch(
            &provider,
            "default",
            vec![
                item(&provider, "chan-1", MediaKind::LiveChannel, "Old Channel"),
                item(&provider, "movie-1", MediaKind::Movie, "Old Movie"),
            ],
            freshness("v1"),
        )
        .unwrap();

    let updated_movie = item(&provider, "movie-1", MediaKind::Movie, "Updated Movie");
    let new_series = item(&provider, "series-1", MediaKind::Series, "New Series");

    let r2 = catalog
        .commit_catalog_batch(
            &provider,
            "default",
            vec![updated_movie.clone(), new_series.clone()],
            freshness("v2"),
        )
        .unwrap();

    assert_eq!(r2.applied_count, 2);
    assert_eq!(r2.tombstoned_count, 1);
    assert!(r2.revision > r1.revision);

    assert_eq!(
        catalog.get_item(&provider, "default", "chan-1").unwrap(),
        None
    );
    assert_eq!(
        catalog.get_item(&provider, "default", "movie-1").unwrap(),
        Some(updated_movie.clone())
    );
    assert_eq!(
        catalog.get_item(&provider, "default", "series-1").unwrap(),
        Some(new_series.clone())
    );

    let items = catalog.list_items(&provider, "default").unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.contains(&updated_movie));
    assert!(items.contains(&new_series));
}

#[test]
fn catalog_scopes_and_providers_are_isolated() {
    let catalog = MemCatalog::new();
    let provider_a = ProviderId("provider-a".to_owned());
    let provider_b = ProviderId("provider-b".to_owned());

    let a_s1 = item(&provider_a, "item-1", MediaKind::Movie, "A scope-1");
    let a_s2 = item(&provider_a, "item-2", MediaKind::Movie, "A scope-2");
    let b_s1 = item(&provider_b, "item-1", MediaKind::Movie, "B scope-1");

    catalog
        .commit_catalog_batch(&provider_a, "scope-1", vec![a_s1], freshness("a1"))
        .unwrap();
    catalog
        .commit_catalog_batch(&provider_a, "scope-2", vec![a_s2.clone()], freshness("a2"))
        .unwrap();
    catalog
        .commit_catalog_batch(&provider_b, "scope-1", vec![b_s1.clone()], freshness("b1"))
        .unwrap();

    let cleared = catalog
        .commit_catalog_batch(&provider_a, "scope-1", vec![], freshness("a1-empty"))
        .unwrap();
    assert_eq!(cleared.applied_count, 0);
    assert_eq!(cleared.tombstoned_count, 1);

    assert!(catalog.list_items(&provider_a, "scope-1").unwrap().is_empty());
    assert_eq!(catalog.list_items(&provider_a, "scope-2").unwrap(), vec![a_s2]);
    assert_eq!(catalog.list_items(&provider_b, "scope-1").unwrap(), vec![b_s1]);
}

#[test]
fn epg_batch_commit_lists_by_channel_and_day_and_tombstones() {
    let catalog = MemCatalog::new();
    let provider = ProviderId("provider-a".to_owned());

    assert!(catalog
        .list_epg(&provider, "chan-1", "2026-01-01")
        .unwrap()
        .is_empty());

    let c1_early = epg("chan-1", "Morning", 1_700_000_000, 1_700_003_600);
    let c1_late = epg("chan-1", "Noon", 1_700_003_600, 1_700_007_200);
    let c2_only = epg("chan-2", "Evening", 1_700_007_200, 1_700_010_800);

    let r1 = catalog
        .commit_epg_batch(
            &provider,
            "2026-01-01",
            vec![c1_early.clone(), c1_late.clone(), c2_only.clone()],
            freshness("epg-v1"),
        )
        .unwrap();

    assert_eq!(r1.applied_count, 3);
    assert_eq!(r1.tombstoned_count, 0);
    assert!(r1.revision >= 1);

    let ch1 = catalog.list_epg(&provider, "chan-1", "2026-01-01").unwrap();
    assert_eq!(ch1.len(), 2);
    assert!(ch1.contains(&c1_early));
    assert!(ch1.contains(&c1_late));

    assert_eq!(
        catalog.list_epg(&provider, "chan-2", "2026-01-01").unwrap(),
        vec![c2_only]
    );
    assert!(catalog
        .list_epg(&provider, "chan-1", "2026-01-02")
        .unwrap()
        .is_empty());

    let c1_updated = epg("chan-1", "Special", 1_700_000_000, 1_700_007_200);
    let r2 = catalog
        .commit_epg_batch(
            &provider,
            "2026-01-01",
            vec![c1_updated.clone()],
            freshness("epg-v2"),
        )
        .unwrap();

    assert_eq!(r2.applied_count, 1);
    assert!(r2.tombstoned_count >= 1);
    assert!(r2.revision > r1.revision);
    assert_eq!(
        catalog.list_epg(&provider, "chan-1", "2026-01-01").unwrap(),
        vec![c1_updated]
    );
    assert!(catalog
        .list_epg(&provider, "chan-2", "2026-01-01")
        .unwrap()
        .is_empty());
}

#[test]
fn revisions_are_strictly_monotonic_across_catalog_and_epg_commits() {
    let catalog = MemCatalog::new();
    let provider = ProviderId("provider-mono".to_owned());

    let r1 = catalog
        .commit_catalog_batch(
            &provider,
            "live",
            vec![item(&provider, "c1", MediaKind::LiveChannel, "C1")],
            freshness("r1"),
        )
        .unwrap();
    let r2 = catalog
        .commit_epg_batch(
            &provider,
            "2026-01-01",
            vec![epg("c1", "Show", 100, 200)],
            freshness("r2"),
        )
        .unwrap();
    let r3 = catalog
        .commit_catalog_batch(
            &provider,
            "vod",
            vec![item(&provider, "m1", MediaKind::Movie, "M1")],
            freshness("r3"),
        )
        .unwrap();

    assert!(r1.revision >= 1);
    assert!(r2.revision > r1.revision);
    assert!(r3.revision > r2.revision);
}

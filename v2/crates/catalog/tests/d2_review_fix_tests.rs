//! Regression tests for PR #141 review findings on `catalog`.

use catalog::{CatalogReadPort, MemCatalog};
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
fn find_item_by_id_breaks_ties_deterministically_by_provider_then_scope() {
    let provider_a = ProviderId("a".to_owned());
    let provider_b = ProviderId("b".to_owned());

    for iteration in 0..32 {
        let catalog = MemCatalog::new();
        let dup_b = item(&provider_b, "dup", "From B");
        let dup_a_zeta = item(&provider_a, "dup", "From A Zeta");
        let dup_a_alpha = item(&provider_a, "dup", "From A Alpha");

        if iteration % 2 == 0 {
            catalog
                .commit_catalog_batch(&provider_b, "scope-1", vec![dup_b], freshness("b"))
                .expect("commit b");
            catalog
                .commit_catalog_batch(&provider_a, "zeta", vec![dup_a_zeta], freshness("az"))
                .expect("commit a zeta");
            catalog
                .commit_catalog_batch(
                    &provider_a,
                    "alpha",
                    vec![dup_a_alpha.clone()],
                    freshness("aa"),
                )
                .expect("commit a alpha");
        } else {
            catalog
                .commit_catalog_batch(
                    &provider_a,
                    "alpha",
                    vec![dup_a_alpha.clone()],
                    freshness("aa"),
                )
                .expect("commit a alpha");
            catalog
                .commit_catalog_batch(&provider_a, "zeta", vec![dup_a_zeta], freshness("az"))
                .expect("commit a zeta");
            catalog
                .commit_catalog_batch(&provider_b, "scope-1", vec![dup_b], freshness("b"))
                .expect("commit b");
        }

        assert_eq!(
            catalog.find_item_by_id("dup").expect("find dup"),
            Some(dup_a_alpha),
            "iteration {iteration} should select minimum (provider, scope)"
        );
    }
}

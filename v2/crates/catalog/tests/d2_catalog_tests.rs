//! Wave 2 slice D2 acceptance tests for `catalog::CatalogSearchPort`
//! and `catalog::CatalogReadPort::find_item_by_id`.

use catalog::{CatalogReadPort, CatalogSearchPort, MemCatalog};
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

fn assert_search_port<T: CatalogSearchPort + Send + Sync>() {}

#[test]
fn mem_catalog_satisfies_catalog_search_port() {
    assert_search_port::<MemCatalog>();
}

#[test]
fn find_item_by_id_finds_items_across_providers_and_scopes() {
    let catalog = MemCatalog::new();
    let alpha = ProviderId("provider-alpha".to_owned());
    let beta = ProviderId("provider-beta".to_owned());
    let gamma = ProviderId("provider-gamma".to_owned());

    let item_a = item(&alpha, "alpha-ch-1", MediaKind::LiveChannel, "Alpha Channel");
    let item_b = item(&beta, "beta-mv-2", MediaKind::Movie, "Beta Movie");
    let item_g = item(&gamma, "gamma-sr-3", MediaKind::Series, "Gamma Series");

    catalog
        .commit_catalog_batch(&alpha, "live", vec![item_a.clone()], freshness("a1"))
        .expect("commit alpha");
    catalog
        .commit_catalog_batch(&beta, "vod", vec![item_b.clone()], freshness("b1"))
        .expect("commit beta");
    catalog
        .commit_catalog_batch(&gamma, "series", vec![item_g.clone()], freshness("g1"))
        .expect("commit gamma");

    assert_eq!(
        catalog.find_item_by_id("alpha-ch-1").expect("find alpha"),
        Some(item_a)
    );
    assert_eq!(
        catalog.find_item_by_id("beta-mv-2").expect("find beta"),
        Some(item_b)
    );
    assert_eq!(
        catalog.find_item_by_id("gamma-sr-3").expect("find gamma"),
        Some(item_g)
    );
    assert_eq!(
        catalog.find_item_by_id("does-not-exist").expect("find missing"),
        None
    );
}

#[test]
fn find_item_by_id_returns_none_after_tombstone() {
    let catalog = MemCatalog::new();
    let provider = ProviderId("provider-alpha".to_owned());
    let movie = item(&provider, "m-tomb", MediaKind::Movie, "Temporary Movie");

    catalog
        .commit_catalog_batch(&provider, "vod", vec![movie.clone()], freshness("v1"))
        .expect("commit movie");
    assert_eq!(
        catalog.find_item_by_id("m-tomb").expect("find before tombstone"),
        Some(movie)
    );

    catalog
        .commit_catalog_batch(&provider, "vod", Vec::new(), freshness("v2"))
        .expect("tombstone batch");
    assert_eq!(
        catalog.find_item_by_id("m-tomb").expect("find after tombstone"),
        None
    );
}

#[test]
fn mem_catalog_search_matches_titles_respects_limit_and_tombstones() {
    let catalog = MemCatalog::new();
    let ua = ProviderId("provider-ua".to_owned());
    let intl = ProviderId("provider-intl".to_owned());

    let kyiv = item(&ua, "ua-kyiv", MediaKind::Movie, "Київ вечірній");
    let yizhak = item(&ua, "ua-yizhak", MediaKind::Series, "Їжачок і єнот");
    let gazda = item(&ua, "ua-gazda", MediaKind::Movie, "Ґазда у місті");
    let yo = item(&ua, "ru-yo", MediaKind::Movie, "Ёжик в тумане");
    let news_one = item(&intl, "news-1", MediaKind::LiveChannel, "News One");
    let news_two = item(&intl, "news-2", MediaKind::LiveChannel, "News Two");

    catalog
        .commit_catalog_batch(
            &ua,
            "vod",
            vec![kyiv.clone(), yizhak.clone(), gazda.clone(), yo.clone()],
            freshness("ua-1"),
        )
        .expect("commit ua batch");
    catalog
        .commit_catalog_batch(
            &intl,
            "live",
            vec![news_one, news_two],
            freshness("intl-1"),
        )
        .expect("commit intl batch");

    let kyiv_hits = CatalogSearchPort::search(&catalog, "київ", 10).expect("search kyiv");
    assert_eq!(kyiv_hits.len(), 1);
    assert_eq!(kyiv_hits[0].id, "ua-kyiv");
    assert_eq!(kyiv_hits[0].title, "Київ вечірній");

    let yizhak_hits = CatalogSearchPort::search(&catalog, "ЇЖАЧОК", 10).expect("search yi");
    assert_eq!(yizhak_hits.len(), 1);
    assert_eq!(yizhak_hits[0].id, "ua-yizhak");

    let yenot_hits = CatalogSearchPort::search(&catalog, "єнот", 10).expect("search ye");
    assert_eq!(yenot_hits.len(), 1);
    assert_eq!(yenot_hits[0].id, "ua-yizhak");

    let gazda_hits = CatalogSearchPort::search(&catalog, "ґазда", 10).expect("search ghe");
    assert_eq!(gazda_hits.len(), 1);
    assert_eq!(gazda_hits[0].id, "ua-gazda");

    let yo_hits = CatalogSearchPort::search(&catalog, "ёжик", 10).expect("search yo");
    assert_eq!(yo_hits.len(), 1);
    assert_eq!(yo_hits[0].id, "ru-yo");

    let limited = CatalogSearchPort::search(&catalog, "news", 1).expect("search limit 1");
    assert_eq!(limited.len(), 1);
    assert!(CatalogSearchPort::search(&catalog, "news", 0)
        .expect("search limit 0")
        .is_empty());
    assert!(CatalogSearchPort::search(&catalog, "   ", 10)
        .expect("search blank")
        .is_empty());

    catalog
        .commit_catalog_batch(&ua, "vod", vec![yizhak, gazda, yo], freshness("ua-2"))
        .expect("tombstone kyiv");
    assert!(CatalogSearchPort::search(&catalog, "київ", 10)
        .expect("search tombstoned kyiv")
        .is_empty());
}

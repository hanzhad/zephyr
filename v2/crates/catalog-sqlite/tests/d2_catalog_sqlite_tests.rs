//! Wave 2 slice D2 acceptance tests for `catalog-sqlite` FTS5 v2 migration,
//! `CatalogSearchPort`, `find_item_by_id`, and large-row hydration without `group_concat`.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use catalog::{CatalogReadPort, CatalogSearchPort};
use catalog_sqlite::SqliteCatalogStore;
use contracts::common::AssetId;
use contracts::data::{CatalogIngestPort, FreshnessMeta};
use contracts::provider::{DrmScheme, MediaItem, MediaKind, ProviderId};
use sqlite_core::{SqlValue, SqliteDb};

struct TempDbPath {
    path: PathBuf,
}

impl TempDbPath {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "catalog_sqlite_d2_{label}_{}_{nanos}.db",
            std::process::id()
        ));
        Self { path }
    }
}

impl Drop for TempDbPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let wal = PathBuf::from(format!("{}-wal", self.path.display()));
        let shm = PathBuf::from(format!("{}-shm", self.path.display()));
        let _ = std::fs::remove_file(wal);
        let _ = std::fs::remove_file(shm);
    }
}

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
fn sqlite_catalog_store_satisfies_catalog_search_port() {
    assert_search_port::<SqliteCatalogStore>();
}

#[test]
fn find_item_by_id_finds_active_items_across_providers_and_skips_tombstoned() {
    let temp = TempDbPath::new("find_by_id");
    let alpha = ProviderId("provider-alpha".to_owned());
    let beta = ProviderId("provider-beta".to_owned());

    let item_a = item(&alpha, "item-alpha-1", MediaKind::LiveChannel, "Alpha Live");
    let item_b = item(&beta, "item-beta-2", MediaKind::Movie, "Beta Movie");
    let item_tomb = item(&alpha, "item-tomb-3", MediaKind::Series, "Soon Removed");

    {
        let store = SqliteCatalogStore::open(&temp.path).expect("open store");
        store
            .commit_catalog_batch(
                &alpha,
                "live",
                vec![item_a.clone(), item_tomb.clone()],
                freshness("a1"),
            )
            .expect("commit alpha");
        store
            .commit_catalog_batch(&beta, "vod", vec![item_b.clone()], freshness("b1"))
            .expect("commit beta");

        assert_eq!(store.find_item_by_id("item-alpha-1").unwrap(), Some(item_a.clone()));
        assert_eq!(store.find_item_by_id("item-beta-2").unwrap(), Some(item_b.clone()));
        assert_eq!(store.find_item_by_id("item-tomb-3").unwrap(), Some(item_tomb));
        assert_eq!(store.find_item_by_id("missing").unwrap(), None);

        store
            .commit_catalog_batch(&alpha, "live", vec![item_a.clone()], freshness("a2"))
            .expect("tombstone item_tomb");
        assert_eq!(store.find_item_by_id("item-tomb-3").unwrap(), None);
    }

    let reopened = SqliteCatalogStore::open(&temp.path).expect("reopen store");
    assert_eq!(reopened.find_item_by_id("item-alpha-1").unwrap(), Some(item_a));
    assert_eq!(reopened.find_item_by_id("item-beta-2").unwrap(), Some(item_b));
    assert_eq!(reopened.find_item_by_id("item-tomb-3").unwrap(), None);
}

#[test]
fn fts5_v2_migration_creates_index_and_fts_options() {
    let temp = TempDbPath::new("fts5_schema");
    {
        let _store = SqliteCatalogStore::open(&temp.path).expect("open store");
    }

    let ro = SqliteDb::open_read_only(&temp.path).expect("open read-only");
    let rows = ro
        .query_rows(
            "SELECT type, name, sql FROM sqlite_master WHERE sql IS NOT NULL;",
            &[],
        )
        .expect("query sqlite_master");

    let mut has_item_id_index = false;
    let mut fts_sql: Option<String> = None;

    for row in rows {
        let obj_type = match row.first() {
            Some(SqlValue::Text(s)) => s.as_str(),
            _ => continue,
        };
        let name = match row.get(1) {
            Some(SqlValue::Text(s)) => s.as_str(),
            _ => continue,
        };
        let sql = match row.get(2) {
            Some(SqlValue::Text(s)) => s.to_owned(),
            _ => continue,
        };
        if obj_type == "index" && name == "idx_catalog_items_item_id" {
            has_item_id_index = true;
        }
        if obj_type == "table" && sql.to_ascii_lowercase().contains("fts5") {
            fts_sql = Some(sql);
        }
    }

    assert!(
        has_item_id_index,
        "expected migration to create index idx_catalog_items_item_id"
    );

    let ddl = fts_sql.expect("expected migration to create an FTS5 virtual table");
    let ddl_lower = ddl.to_ascii_lowercase();
    assert!(
        ddl_lower.contains("unicode61"),
        "expected FTS5 table to use unicode61 tokenizer, got: {ddl}"
    );
    assert!(
        ddl_lower.contains("remove_diacritics 0"),
        "expected FTS5 table to specify remove_diacritics 0, got: {ddl}"
    );
    let normalized_ddl = ddl_lower.replace('"', "'");
    assert!(
        normalized_ddl.contains("prefix='2 3'") || normalized_ddl.contains("prefix = '2 3'"),
        "expected FTS5 table to specify prefix='2 3', got: {ddl}"
    );
}

#[test]
fn fts5_preserves_cyrillic_and_ukrainian_characters_and_prefix_search() {
    let temp = TempDbPath::new("fts5_diacritics");
    let provider = ProviderId("provider-ua".to_owned());

    let batch = vec![
        item(&provider, "ua-yizhak", MediaKind::Movie, "Їжак у лісі"),
        item(&provider, "alt-izhak", MediaKind::Movie, "Ижак у лесі"),
        item(&provider, "ru-yolka", MediaKind::Movie, "Ёлка зелёная"),
        item(&provider, "alt-elka", MediaKind::Movie, "Елка зеленая"),
        item(&provider, "ua-kyiv", MediaKind::Movie, "Київ вечірній"),
        item(&provider, "alt-kiev", MediaKind::Movie, "Киев вечерний"),
        item(&provider, "ua-yenot", MediaKind::Series, "Єнот у дворі"),
        item(&provider, "alt-enot", MediaKind::Series, "Енот во дворе"),
        item(&provider, "ua-gazda", MediaKind::Movie, "Ґазда на селі"),
        item(&provider, "alt-gazda", MediaKind::Movie, "Газда на селі"),
    ];

    {
        let store = SqliteCatalogStore::open(&temp.path).expect("open store");
        store
            .commit_catalog_batch(&provider, "vod", batch, freshness("ua-v1"))
            .expect("commit batch");

        let yizhak = CatalogSearchPort::search(&store, "їжак", 10).expect("search їжак");
        assert!(yizhak.iter().any(|h| h.id == "ua-yizhak"));
        assert!(!yizhak.iter().any(|h| h.id == "alt-izhak"));

        let yolka = CatalogSearchPort::search(&store, "ёлка", 10).expect("search ёлка");
        assert!(yolka.iter().any(|h| h.id == "ru-yolka"));
        assert!(!yolka.iter().any(|h| h.id == "alt-elka"));

        let kyiv = CatalogSearchPort::search(&store, "київ", 10).expect("search київ");
        assert!(kyiv.iter().any(|h| h.id == "ua-kyiv"));
        assert!(!kyiv.iter().any(|h| h.id == "alt-kiev"));

        let yenot = CatalogSearchPort::search(&store, "єнот", 10).expect("search єнот");
        assert!(yenot.iter().any(|h| h.id == "ua-yenot"));
        assert!(!yenot.iter().any(|h| h.id == "alt-enot"));

        let gazda = CatalogSearchPort::search(&store, "ґазда", 10).expect("search ґазда");
        assert!(gazda.iter().any(|h| h.id == "ua-gazda"));
        assert!(!gazda.iter().any(|h| h.id == "alt-gazda"));

        let prefix2 = CatalogSearchPort::search(&store, "ки", 10).expect("2-char prefix");
        assert!(prefix2.iter().any(|h| h.id == "ua-kyiv"));

        let prefix3 = CatalogSearchPort::search(&store, "їжа", 10).expect("3-char prefix");
        assert!(prefix3.iter().any(|h| h.id == "ua-yizhak"));
    }

    let reopened = SqliteCatalogStore::open(&temp.path).expect("reopen store");
    let kyiv_after = CatalogSearchPort::search(&reopened, "київ", 10).expect("search after reopen");
    assert!(kyiv_after.iter().any(|h| h.id == "ua-kyiv"));
    assert!(!kyiv_after.iter().any(|h| h.id == "alt-kiev"));
}

#[test]
fn hydrates_and_searches_over_1000_large_rows_without_group_concat_failure() {
    let temp = TempDbPath::new("large_hydration");
    let provider = ProviderId("provider-bulk".to_owned());
    let total_rows = 1_200_usize;
    let long_category = "K".repeat(1_024);

    let mut batch = Vec::with_capacity(total_rows);
    for idx in 0..total_rows {
        let title = if idx == total_rows - 1 {
            "Фінальний маркер Київ".to_owned()
        } else {
            format!("Bulk Channel Entry {idx:04}")
        };
        batch.push(MediaItem {
            id: format!("bulk-{idx:04}"),
            provider: provider.clone(),
            kind: MediaKind::LiveChannel,
            title,
            category: Some(long_category.clone()),
            poster_asset: Some(AssetId(format!("poster-bulk-{idx:04}"))),
            duration_sec: None,
            drm_scheme: DrmScheme::None,
        });
    }

    {
        let store = SqliteCatalogStore::open(&temp.path).expect("open store");
        let receipt = store
            .commit_catalog_batch(&provider, "live", batch, freshness("bulk-v1"))
            .expect("commit 1200 large rows");
        assert_eq!(receipt.applied_count, total_rows);
    }

    // Reopening must stream rows via query_each/query_rows rather than group_concat (> 1 MB).
    let reopened = SqliteCatalogStore::open(&temp.path).expect("reopen store with >1MB payload");
    let listed = reopened
        .list_items(&provider, "live")
        .expect("list_items after reopen");
    assert_eq!(listed.len(), total_rows);

    assert!(reopened
        .find_item_by_id("bulk-0000")
        .expect("find first")
        .is_some());
    assert!(reopened
        .find_item_by_id("bulk-1199")
        .expect("find last")
        .is_some());

    let marker_hits =
        CatalogSearchPort::search(&reopened, "Фінальний маркер Київ", 10).expect("search marker");
    assert_eq!(marker_hits.len(), 1);
    assert_eq!(marker_hits[0].id, "bulk-1199");
}

//! Executable `[test-writer]` acceptance tests for D2b (`v2/crates/catalog-sqlite`):
//! - Schema migration v1 -> v2 (`title_norm`, `idx_catalog_items_item_id`, FTS5 `catalog_items_fts`)
//! - Drop `group_concat` 1 MB truncation bug
//! - 3-tier bounded `CatalogSearchPort` search (exact/prefix `title_norm`, FTS5, `instr` fallback)
//! - Deterministic `find_item_by_id`

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use catalog::{CatalogReadPort, CatalogSearchPort};
use catalog_sqlite::SqliteCatalogStore;
use contracts::common::AssetId;
use contracts::data::{CatalogIngestPort, FreshnessMeta};
use contracts::provider::{DrmScheme, MediaItem, MediaKind, ProviderId};
use search::normalize_query;
use sqlite_core::{Migration, SqlValue, SqliteDb};

const V1_SCHEMA_MIGRATION: Migration = Migration {
    version: 1,
    name: "catalog_sqlite_v1",
    sql: "
        CREATE TABLE IF NOT EXISTS catalog_meta (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            revision INTEGER NOT NULL
        );
        INSERT OR IGNORE INTO catalog_meta (id, revision) VALUES (1, 0);
        CREATE TABLE IF NOT EXISTS catalog_items (
            provider TEXT NOT NULL, scope TEXT NOT NULL, item_id TEXT NOT NULL,
            title TEXT NOT NULL, payload_json TEXT NOT NULL, revision INTEGER NOT NULL,
            tombstoned INTEGER NOT NULL DEFAULT 0, fetched_at_epoch_sec INTEGER NOT NULL,
            ttl_sec INTEGER NOT NULL, etag TEXT,
            PRIMARY KEY (provider, scope, item_id)
        );
        CREATE INDEX IF NOT EXISTS idx_catalog_items_active
            ON catalog_items (provider, scope, tombstoned);
        CREATE TABLE IF NOT EXISTS epg_entries (
            provider TEXT NOT NULL, day_utc TEXT NOT NULL, channel_id TEXT NOT NULL,
            start_epoch_sec INTEGER NOT NULL, end_epoch_sec INTEGER NOT NULL,
            payload_json TEXT NOT NULL, revision INTEGER NOT NULL,
            tombstoned INTEGER NOT NULL DEFAULT 0, fetched_at_epoch_sec INTEGER NOT NULL,
            ttl_sec INTEGER NOT NULL, etag TEXT,
            PRIMARY KEY (provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec)
        );
        CREATE INDEX IF NOT EXISTS idx_epg_entries_active
            ON epg_entries (provider, day_utc, channel_id, tombstoned);
    ",
};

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

fn unique_db_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after unix epoch")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "zephyr-catalog-sqlite-d2b-{label}-{}-{nanos}.db",
        std::process::id()
    ))
}

fn cleanup_db_files(path: &Path) {
    let _ = std::fs::remove_file(path);
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let _ = std::fs::remove_file(wal);
    let mut shm = path.as_os_str().to_owned();
    shm.push("-shm");
    let _ = std::fs::remove_file(shm);
}

fn sql_text(row: &[SqlValue], idx: usize) -> &str {
    match row.get(idx) {
        Some(SqlValue::Text(s)) => s.as_str(),
        other => panic!("expected TEXT at column {idx}, got {other:?}"),
    }
}

fn normalize_sql_spacing(sql: &str) -> String {
    let lower = sql.to_lowercase();
    let collapsed: String = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.replace("prefix = '2 3'", "prefix='2 3'")
}

fn insert_v1_row(db: &SqliteDb, scope: &str, media: &MediaItem, tombstoned: i64) {
    let payload_json = serde_json::to_string(media).expect("serialize MediaItem");
    db.with_transaction(|tx| {
        tx.execute(
            "INSERT INTO catalog_items (
                provider, scope, item_id, title, payload_json, revision,
                tombstoned, fetched_at_epoch_sec, ttl_sec, etag
            ) VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, 1700000000, 300, 'v1');",
            &[
                SqlValue::Text(media.provider.0.clone()),
                SqlValue::Text(scope.to_owned()),
                SqlValue::Text(media.id.clone()),
                SqlValue::Text(media.title.clone()),
                SqlValue::Text(payload_json),
                SqlValue::Integer(tombstoned),
            ],
        )
    })
    .expect("insert v1 catalog row");
}

#[test]
fn migration_v1_to_v2_creates_schema_and_backfills_existing_rows() {
    let path = unique_db_path("migrate-v1-v2");
    cleanup_db_files(&path);

    let prov_ua = ProviderId("prov-ua".to_owned());
    let prov_lat = ProviderId("prov-lat".to_owned());
    let kyiv = item(&prov_ua, "ua-kyiv", MediaKind::Movie, "Київ вечірній");
    let yizhak = item(&prov_ua, "ua-yizhak", MediaKind::Series, "Їжачок і єнот");
    let cafe = item(&prov_lat, "lat-cafe", MediaKind::Movie, "Café Noir");
    let ghost = item(&prov_ua, "ghost-1", MediaKind::Movie, "Ghost Kyiv");

    {
        let db = SqliteDb::open(&path).expect("open v1 db");
        assert!(db.has_fts5().expect("check fts5 support"));
        db.run_migrations(&[V1_SCHEMA_MIGRATION])
            .expect("apply v1 schema");
        insert_v1_row(&db, "vod", &kyiv, 0);
        insert_v1_row(&db, "vod", &yizhak, 0);
        insert_v1_row(&db, "vod", &cafe, 0);
        insert_v1_row(&db, "vod", &ghost, 1);
    }

    let store = SqliteCatalogStore::open(&path).expect("open store and migrate v1 -> v2");

    {
        let ro = SqliteDb::open_read_only(&path).expect("open migrated db read-only");

        let v2_count = ro
            .query_i64("SELECT COUNT(*) FROM _schema_migrations WHERE version = 2;")
            .expect("query _schema_migrations");
        assert_eq!(v2_count, 1, "expected schema migration version 2 to be applied");

        let columns = ro
            .query_rows("PRAGMA table_info(catalog_items);", &[])
            .expect("query table_info");
        let has_title_norm = columns.iter().any(|row| sql_text(row, 1) == "title_norm");
        assert!(
            has_title_norm,
            "expected catalog_items to contain title_norm column after v2 migration"
        );

        let index_sql_rows = ro
            .query_rows(
                "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'idx_catalog_items_item_id';",
                &[],
            )
            .expect("query idx_catalog_items_item_id");
        assert_eq!(
            index_sql_rows.len(),
            1,
            "expected idx_catalog_items_item_id index to exist"
        );
        let idx_sql = sql_text(&index_sql_rows[0], 0).to_lowercase();
        assert!(
            idx_sql.contains("catalog_items") && idx_sql.contains("item_id"),
            "idx_catalog_items_item_id must index catalog_items(item_id), got: {idx_sql}"
        );

        let fts_rows = ro
            .query_rows(
                "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'catalog_items_fts';",
                &[],
            )
            .expect("query catalog_items_fts");
        assert_eq!(
            fts_rows.len(),
            1,
            "expected catalog_items_fts virtual table to exist"
        );
        let fts_sql = normalize_sql_spacing(sql_text(&fts_rows[0], 0));
        assert!(
            fts_sql.contains("fts5"),
            "catalog_items_fts must use FTS5, got: {fts_sql}"
        );
        assert!(
            fts_sql.contains("unicode61") && fts_sql.contains("remove_diacritics 0"),
            "catalog_items_fts must configure unicode61 remove_diacritics 0, got: {fts_sql}"
        );
        assert!(
            fts_sql.contains("prefix='2 3'"),
            "catalog_items_fts must configure prefix='2 3', got: {fts_sql}"
        );

        for expected in [&kyiv, &yizhak, &cafe] {
            let rows = ro
                .query_rows(
                    "SELECT title_norm FROM catalog_items WHERE provider = ?1 AND scope = 'vod' AND item_id = ?2;",
                    &[
                        SqlValue::Text(expected.provider.0.clone()),
                        SqlValue::Text(expected.id.clone()),
                    ],
                )
                .expect("query backfilled title_norm");
            assert_eq!(rows.len(), 1);
            assert_eq!(
                sql_text(&rows[0], 0),
                normalize_query(&expected.title),
                "title_norm must be backfilled for {}",
                expected.id
            );
        }

        let fts_count = ro
            .query_i64("SELECT COUNT(*) FROM catalog_items_fts;")
            .expect("count backfilled fts rows");
        assert!(
            fts_count >= 3,
            "expected backfilled active rows in catalog_items_fts, got {fts_count}"
        );
    }

    let kyiv_hits = CatalogSearchPort::search(&store, "київ", 10).expect("search migrated kyiv");
    assert_eq!(kyiv_hits.len(), 1);
    assert_eq!(kyiv_hits[0].id, "ua-kyiv");

    let cafe_hits = CatalogSearchPort::search(&store, "café", 10).expect("search migrated cafe");
    assert_eq!(cafe_hits.len(), 1);
    assert_eq!(cafe_hits[0].id, "lat-cafe");

    assert!(
        CatalogSearchPort::search(&store, "ghost", 10)
            .expect("search tombstoned row")
            .is_empty(),
        "tombstoned v1 row must not appear in search results after v2 migration"
    );

    cleanup_db_files(&path);
}

#[test]
fn exact_and_prefix_rank_before_fts5_and_substring_cyrillic_and_latin() {
    let store = SqliteCatalogStore::open_in_memory().expect("open_in_memory");
    let prov = ProviderId("prov-rank".to_owned());

    let batch = vec![
        // Cyrillic ranking tiers
        item(&prov, "cyr-sub", MediaKind::Movie, "СуперКиївський"),
        item(&prov, "cyr-fts", MediaKind::Movie, "Вечірній Київ"),
        item(&prov, "cyr-prefix", MediaKind::Movie, "Київ вечірній"),
        item(&prov, "cyr-exact", MediaKind::Movie, "Київ"),
        // Latin diacritics vs plain
        item(&prov, "lat-diac-sub", MediaKind::Movie, "Decafé Blend"),
        item(&prov, "lat-diac-fts", MediaKind::Movie, "Le Café"),
        item(&prov, "lat-diac-prefix", MediaKind::Movie, "Café Noir"),
        item(&prov, "lat-diac-exact", MediaKind::Movie, "Café"),
        item(&prov, "lat-plain-exact", MediaKind::Movie, "Cafe"),
        item(&prov, "lat-plain-prefix", MediaKind::Movie, "Cafe Noir"),
        // Ukrainian vs Russian distinct letters
        item(&prov, "ua-ye", MediaKind::Movie, "Єнот у лісі"),
        item(&prov, "ru-e", MediaKind::Movie, "Енот у лісі"),
        item(&prov, "ua-yi", MediaKind::Movie, "Їжа на ніч"),
        item(&prov, "ru-i", MediaKind::Movie, "Ижа на ніч"),
    ];
    store
        .commit_catalog_batch(&prov, "vod", batch, freshness("rank-v1"))
        .expect("commit ranking batch");

    let cyr_lower: Vec<String> = CatalogSearchPort::search(&store, "київ", 10)
        .expect("search cyrillic lower")
        .into_iter()
        .map(|h| h.id)
        .collect();
    let cyr_upper: Vec<String> = CatalogSearchPort::search(&store, "КИЇВ", 10)
        .expect("search cyrillic upper")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(
        cyr_lower,
        vec!["cyr-exact", "cyr-prefix", "cyr-fts", "cyr-sub"]
    );
    assert_eq!(cyr_upper, cyr_lower);

    let cafe_diac: Vec<String> = CatalogSearchPort::search(&store, "café", 10)
        .expect("search latin diacritic lower")
        .into_iter()
        .map(|h| h.id)
        .collect();
    let cafe_diac_upper: Vec<String> = CatalogSearchPort::search(&store, "CAFÉ", 10)
        .expect("search latin diacritic upper")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(cafe_diac_upper, cafe_diac);
    assert_eq!(cafe_diac[0], "lat-diac-exact");
    assert_eq!(cafe_diac[1], "lat-diac-prefix");
    assert!(cafe_diac.contains(&"lat-diac-fts".to_owned()));
    assert!(cafe_diac.contains(&"lat-diac-sub".to_owned()));
    assert!(
        !cafe_diac.contains(&"lat-plain-exact".to_owned())
            && !cafe_diac.contains(&"lat-plain-prefix".to_owned()),
        "diacritic query 'café' must not match plain 'cafe': {cafe_diac:?}"
    );

    let cafe_plain: Vec<String> = CatalogSearchPort::search(&store, "cafe", 10)
        .expect("search latin plain")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(cafe_plain, vec!["lat-plain-exact", "lat-plain-prefix"]);

    let ye_hits: Vec<String> = CatalogSearchPort::search(&store, "єнот", 10)
        .expect("search ukrainian ye")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(ye_hits, vec!["ua-ye"]);

    let e_hits: Vec<String> = CatalogSearchPort::search(&store, "енот", 10)
        .expect("search cyrillic e")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(e_hits, vec!["ru-e"]);

    let yi_hits: Vec<String> = CatalogSearchPort::search(&store, "їжа", 10)
        .expect("search ukrainian yi")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(yi_hits, vec!["ua-yi"]);
}

#[test]
fn large_catalog_exceeds_group_concat_limit_without_truncation() {
    let path = unique_db_path("large-no-trunc");
    cleanup_db_files(&path);

    let prov = ProviderId("prov-large".to_owned());
    let total = 1_500usize;
    let padding = "x".repeat(800);
    let items: Vec<MediaItem> = (0..total)
        .map(|i| {
            let mut m = item(
                &prov,
                &format!("item-{i:04}"),
                MediaKind::Movie,
                &format!("Catalog Entry marker{i:04}"),
            );
            m.category = Some(padding.clone());
            m
        })
        .collect();
    let expected_first = items[0].clone();
    let expected_mid = items[750].clone();
    let expected_last = items[total - 1].clone();

    {
        let store = SqliteCatalogStore::open(&path).expect("open file-backed store");
        let receipt = store
            .commit_catalog_batch(&prov, "large", items, freshness("large-v1"))
            .expect("commit large catalog");
        assert_eq!(receipt.applied_count, total);

        let listed = store
            .list_items(&prov, "large")
            .expect("list_items must not truncate on large catalog");
        assert_eq!(listed.len(), total);
    }

    {
        let reopened = SqliteCatalogStore::open(&path)
            .expect("reopen large catalog must not fail or truncate hydration");
        let listed = reopened
            .list_items(&prov, "large")
            .expect("list_items after reopen must not truncate");
        assert_eq!(listed.len(), total);

        assert_eq!(
            reopened.find_item_by_id("item-0000").expect("find first"),
            Some(expected_first)
        );
        assert_eq!(
            reopened.find_item_by_id("item-0750").expect("find mid"),
            Some(expected_mid)
        );
        assert_eq!(
            reopened.find_item_by_id("item-1499").expect("find last"),
            Some(expected_last)
        );
        assert_eq!(
            reopened.find_item_by_id("item-missing").expect("find missing"),
            None
        );

        let first_hits = CatalogSearchPort::search(&reopened, "marker0000", 5)
            .expect("search first marker after reopen");
        assert_eq!(first_hits.len(), 1);
        assert_eq!(first_hits[0].id, "item-0000");

        let last_hits = CatalogSearchPort::search(&reopened, "marker1499", 5)
            .expect("search last marker after reopen");
        assert_eq!(last_hits.len(), 1);
        assert_eq!(last_hits[0].id, "item-1499");
    }

    cleanup_db_files(&path);
}

#[test]
fn find_item_by_id_is_deterministic_and_excludes_tombstoned() {
    let store = SqliteCatalogStore::open_in_memory().expect("open_in_memory");
    let prov_b = ProviderId("prov-b".to_owned());
    let prov_a = ProviderId("prov-a".to_owned());

    let b1 = item(&prov_b, "shared-id", MediaKind::Movie, "Title B1");
    let a2 = item(&prov_a, "shared-id", MediaKind::Movie, "Title A2");
    let a1 = item(&prov_a, "shared-id", MediaKind::Movie, "Title A1");

    // Insert in reverse lexicographic (provider, scope) order.
    store
        .commit_catalog_batch(&prov_b, "scope-1", vec![b1.clone()], freshness("f1"))
        .expect("commit b1");
    store
        .commit_catalog_batch(&prov_a, "scope-2", vec![a2.clone()], freshness("f2"))
        .expect("commit a2");
    store
        .commit_catalog_batch(&prov_a, "scope-1", vec![a1.clone()], freshness("f3"))
        .expect("commit a1");

    assert_eq!(
        store.find_item_by_id("shared-id").expect("find min"),
        Some(a1)
    );

    // Tombstone ("prov-a", "scope-1"): next deterministic winner is ("prov-a", "scope-2").
    store
        .commit_catalog_batch(&prov_a, "scope-1", Vec::new(), freshness("f4"))
        .expect("tombstone a1");
    assert_eq!(
        store.find_item_by_id("shared-id").expect("find next min"),
        Some(a2)
    );

    // Tombstone remaining entries: must return None.
    store
        .commit_catalog_batch(&prov_a, "scope-2", Vec::new(), freshness("f5"))
        .expect("tombstone a2");
    assert_eq!(
        store.find_item_by_id("shared-id").expect("find last"),
        Some(b1)
    );

    store
        .commit_catalog_batch(&prov_b, "scope-1", Vec::new(), freshness("f6"))
        .expect("tombstone b1");
    assert_eq!(
        store.find_item_by_id("shared-id").expect("find none"),
        None
    );
}

#[test]
fn tombstoned_excluded_and_limit_respected_across_all_three_tiers() {
    let store = SqliteCatalogStore::open_in_memory().expect("open_in_memory");
    let prov = ProviderId("prov-tiers".to_owned());

    let active = vec![
        // Tier 1: exact / prefix title_norm
        item(&prov, "t1-exact", MediaKind::Movie, "Nova"),
        item(&prov, "t1-prefix-b", MediaKind::Movie, "Nova Beta"),
        item(&prov, "t1-prefix-a", MediaKind::Movie, "Nova Alpha"),
        // Tier 2: FTS5 token match (non-prefix)
        item(&prov, "t2-a", MediaKind::Movie, "Radio Nova"),
        item(&prov, "t2-b", MediaKind::Movie, "Cinema Nova"),
        // Tier 3: instr substring fallback
        item(&prov, "t3-a", MediaKind::Movie, "Supernova"),
        item(&prov, "t3-b", MediaKind::Movie, "Renovation"),
        item(&prov, "t3-sub-only", MediaKind::Movie, "Hypernova"),
    ];
    let to_tombstone = vec![
        item(&prov, "t1-tomb", MediaKind::Movie, "Nova Ghost"),
        item(&prov, "t2-tomb", MediaKind::Movie, "Ghost Nova"),
        item(&prov, "t3-tomb", MediaKind::Movie, "Casanova"),
        item(&prov, "t3-ernov-tomb", MediaKind::Movie, "Cybernova"),
    ];

    store
        .commit_catalog_batch(&prov, "tomb", to_tombstone, freshness("t-v1"))
        .expect("commit items to tombstone");
    store
        .commit_catalog_batch(&prov, "active", active, freshness("a-v1"))
        .expect("commit active items");
    store
        .commit_catalog_batch(&prov, "tomb", Vec::new(), freshness("t-v2"))
        .expect("tombstone all three tiers");

    assert!(CatalogSearchPort::search(&store, "nova", 0)
        .expect("limit 0")
        .is_empty());

    let lim1: Vec<String> = CatalogSearchPort::search(&store, "nova", 1)
        .expect("limit 1")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(lim1, vec!["t1-exact"]);

    let lim2: Vec<String> = CatalogSearchPort::search(&store, "nova", 2)
        .expect("limit 2")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(lim2, vec!["t1-exact", "t1-prefix-a"]);

    let lim3: Vec<String> = CatalogSearchPort::search(&store, "nova", 3)
        .expect("limit 3")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(lim3, vec!["t1-exact", "t1-prefix-a", "t1-prefix-b"]);

    let lim5: Vec<String> = CatalogSearchPort::search(&store, "nova", 5)
        .expect("limit 5")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(lim5.len(), 5);
    assert_eq!(&lim5[..3], &["t1-exact", "t1-prefix-a", "t1-prefix-b"]);
    assert!(lim5[3..].contains(&"t2-a".to_owned()));
    assert!(lim5[3..].contains(&"t2-b".to_owned()));

    let lim10: Vec<String> = CatalogSearchPort::search(&store, "nova", 10)
        .expect("limit 10")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(lim10.len(), 8);
    for tomb_id in ["t1-tomb", "t2-tomb", "t3-tomb", "t3-ernov-tomb"] {
        assert!(
            !lim10.contains(&tomb_id.to_owned()),
            "tombstoned id {tomb_id} must be excluded: {lim10:?}"
        );
    }

    // Tier-3-only query respects limit and excludes tombstoned substring match.
    let sub_lim1 = CatalogSearchPort::search(&store, "ernov", 1).expect("tier 3 limit 1");
    assert_eq!(sub_lim1.len(), 1);
    assert_ne!(sub_lim1[0].id, "t3-ernov-tomb");

    let sub_all: Vec<String> = CatalogSearchPort::search(&store, "ernov", 10)
        .expect("tier 3 all")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(sub_all.len(), 2);
    assert!(sub_all.contains(&"t3-a".to_owned()));
    assert!(sub_all.contains(&"t3-sub-only".to_owned()));
    assert!(!sub_all.contains(&"t3-ernov-tomb".to_owned()));

    // Updating an item title replaces old title in search index.
    store
        .commit_catalog_batch(
            &prov,
            "active",
            vec![item(&prov, "t1-exact", MediaKind::Movie, "Solstice")],
            freshness("a-v2"),
        )
        .expect("update title");
    assert!(CatalogSearchPort::search(&store, "nova", 10)
        .expect("search old title")
        .is_empty());
    let updated: Vec<String> = CatalogSearchPort::search(&store, "solstice", 10)
        .expect("search new title")
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(updated, vec!["t1-exact"]);
}

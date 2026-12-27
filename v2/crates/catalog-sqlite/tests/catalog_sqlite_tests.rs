//! Acceptance tests for `catalog_sqlite::SqliteCatalogStore`.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use catalog::CatalogReadPort;
use catalog_sqlite::SqliteCatalogStore;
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

fn unique_db_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after unix epoch")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "zephyr-catalog-sqlite-{label}-{}-{nanos}.db",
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

fn assert_catalog_ports<T: CatalogIngestPort + CatalogReadPort + Send + Sync>() {}

#[test]
fn sqlite_catalog_store_satisfies_ingest_and_read_ports() {
    assert_catalog_ports::<SqliteCatalogStore>();
}

#[test]
fn catalog_batch_commit_round_trips_list_and_get() {
    let store = SqliteCatalogStore::open_in_memory().expect("open_in_memory must succeed");
    let provider = ProviderId("provider-a".to_owned());

    assert!(store.list_items(&provider, "default").unwrap().is_empty());
    assert_eq!(
        store.get_item(&provider, "default", "chan-1").unwrap(),
        None
    );

    let chan = item(&provider, "chan-1", MediaKind::LiveChannel, "Channel One");
    let movie = item(&provider, "movie-1", MediaKind::Movie, "Movie One");

    let receipt = store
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

    let items = store.list_items(&provider, "default").unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.contains(&chan));
    assert!(items.contains(&movie));

    assert_eq!(
        store.get_item(&provider, "default", "chan-1").unwrap(),
        Some(chan)
    );
    assert_eq!(
        store.get_item(&provider, "default", "movie-1").unwrap(),
        Some(movie)
    );
    assert_eq!(
        store.get_item(&provider, "default", "missing").unwrap(),
        None
    );
}

#[test]
fn catalog_batch_tombstones_removed_items_and_updates_existing() {
    let store = SqliteCatalogStore::open_in_memory().expect("open_in_memory must succeed");
    let provider = ProviderId("provider-a".to_owned());

    let r1 = store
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

    let r2 = store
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
        store.get_item(&provider, "default", "chan-1").unwrap(),
        None
    );
    assert_eq!(
        store.get_item(&provider, "default", "movie-1").unwrap(),
        Some(updated_movie.clone())
    );
    assert_eq!(
        store.get_item(&provider, "default", "series-1").unwrap(),
        Some(new_series.clone())
    );

    let items = store.list_items(&provider, "default").unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.contains(&updated_movie));
    assert!(items.contains(&new_series));
}

#[test]
fn catalog_scopes_and_providers_are_isolated() {
    let store = SqliteCatalogStore::open_in_memory().expect("open_in_memory must succeed");
    let provider_a = ProviderId("provider-a".to_owned());
    let provider_b = ProviderId("provider-b".to_owned());

    let a_s1 = item(&provider_a, "item-1", MediaKind::Movie, "A scope-1");
    let a_s2 = item(&provider_a, "item-2", MediaKind::Movie, "A scope-2");
    let b_s1 = item(&provider_b, "item-1", MediaKind::Movie, "B scope-1");

    store
        .commit_catalog_batch(&provider_a, "scope-1", vec![a_s1], freshness("a1"))
        .unwrap();
    store
        .commit_catalog_batch(&provider_a, "scope-2", vec![a_s2.clone()], freshness("a2"))
        .unwrap();
    store
        .commit_catalog_batch(&provider_b, "scope-1", vec![b_s1.clone()], freshness("b1"))
        .unwrap();

    let cleared = store
        .commit_catalog_batch(&provider_a, "scope-1", vec![], freshness("a1-empty"))
        .unwrap();
    assert_eq!(cleared.applied_count, 0);
    assert_eq!(cleared.tombstoned_count, 1);

    assert!(store.list_items(&provider_a, "scope-1").unwrap().is_empty());
    assert_eq!(store.list_items(&provider_a, "scope-2").unwrap(), vec![a_s2]);
    assert_eq!(store.list_items(&provider_b, "scope-1").unwrap(), vec![b_s1]);
}

#[test]
fn epg_batch_commit_lists_by_channel_and_day_and_tombstones() {
    let store = SqliteCatalogStore::open_in_memory().expect("open_in_memory must succeed");
    let provider = ProviderId("provider-a".to_owned());

    assert!(store
        .list_epg(&provider, "chan-1", "2026-01-01")
        .unwrap()
        .is_empty());

    let c1_early = epg("chan-1", "Morning", 1_700_000_000, 1_700_003_600);
    let c1_late = epg("chan-1", "Noon", 1_700_003_600, 1_700_007_200);
    let c2_only = epg("chan-2", "Evening", 1_700_007_200, 1_700_010_800);

    let r1 = store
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

    let ch1 = store.list_epg(&provider, "chan-1", "2026-01-01").unwrap();
    assert_eq!(ch1.len(), 2);
    assert!(ch1.contains(&c1_early));
    assert!(ch1.contains(&c1_late));

    assert_eq!(
        store.list_epg(&provider, "chan-2", "2026-01-01").unwrap(),
        vec![c2_only]
    );
    assert!(store
        .list_epg(&provider, "chan-1", "2026-01-02")
        .unwrap()
        .is_empty());

    let c1_updated = epg("chan-1", "Special", 1_700_000_000, 1_700_007_200);
    let r2 = store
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
        store.list_epg(&provider, "chan-1", "2026-01-01").unwrap(),
        vec![c1_updated]
    );
    assert!(store
        .list_epg(&provider, "chan-2", "2026-01-01")
        .unwrap()
        .is_empty());
}

#[test]
fn revisions_are_strictly_monotonic_across_catalog_and_epg_commits() {
    let store = SqliteCatalogStore::open_in_memory().expect("open_in_memory must succeed");
    let provider = ProviderId("provider-mono".to_owned());

    let r1 = store
        .commit_catalog_batch(
            &provider,
            "live",
            vec![item(&provider, "c1", MediaKind::LiveChannel, "C1")],
            freshness("r1"),
        )
        .unwrap();
    let r2 = store
        .commit_epg_batch(
            &provider,
            "2026-01-01",
            vec![epg("c1", "Show", 100, 200)],
            freshness("r2"),
        )
        .unwrap();
    let r3 = store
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

#[test]
fn cyrillic_and_ukrainian_search_queries_return_exact_matches() {
    let store = SqliteCatalogStore::open_in_memory().expect("open_in_memory must succeed");
    let provider = ProviderId("provider-ua".to_owned());

    let kyiv = item(&provider, "ua-kyiv", MediaKind::Movie, "Київ вечірній");
    let yizhak = item(
        &provider,
        "ua-yizhak",
        MediaKind::Series,
        "Їжачок і єнот",
    );
    let gazda = item(&provider, "ua-gazda", MediaKind::Movie, "Ґазда у місті");
    let news = item(&provider, "cyr-news", MediaKind::LiveChannel, "Новини дня");

    store
        .commit_catalog_batch(
            &provider,
            "default",
            vec![kyiv.clone(), yizhak.clone(), gazda.clone(), news.clone()],
            freshness("ua-v1"),
        )
        .expect("commit Ukrainian/Cyrillic batch");

    let kyiv_hits = store
        .search("київ вечірній", 10)
        .expect("search Kyiv should succeed");
    assert!(!kyiv_hits.is_empty());
    assert_eq!(kyiv_hits[0].id, "ua-kyiv");
    assert_eq!(kyiv_hits[0].title, "Київ вечірній");

    let yizhak_hits = store
        .search("ЇЖАЧОК І ЄНОТ", 10)
        .expect("search Ukrainian yi/ye should succeed");
    assert!(!yizhak_hits.is_empty());
    assert_eq!(yizhak_hits[0].id, "ua-yizhak");

    let gazda_hits = store
        .search("ґазда", 10)
        .expect("search Ukrainian ghe-with-upturn should succeed");
    assert!(!gazda_hits.is_empty());
    assert_eq!(gazda_hits[0].id, "ua-gazda");

    let news_hits = store
        .search("новини дня", 10)
        .expect("search Cyrillic news should succeed");
    assert!(!news_hits.is_empty());
    assert_eq!(news_hits[0].id, "cyr-news");

    assert!(store.search("   ", 10).unwrap().is_empty());
    assert!(store.search("київ", 0).unwrap().is_empty());

    // Tombstoned items must disappear from search results.
    store
        .commit_catalog_batch(&provider, "default", vec![news], freshness("ua-v2"))
        .expect("commit tombstone batch");
    assert!(store.search("київ вечірній", 10).unwrap().is_empty());
    let remaining = store.search("новини дня", 10).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, "cyr-news");
}

#[test]
fn persists_catalog_epg_and_search_across_reopen() {
    let path = unique_db_path("reopen");
    cleanup_db_files(&path);

    let provider = ProviderId("provider-persist".to_owned());
    let movie = item(&provider, "m-ua-1", MediaKind::Movie, "Тіні забутих предків");
    let show = epg("chan-ua", "Вечірні новини", 1_700_000_000, 1_700_003_600);

    let r1 = {
        let store = SqliteCatalogStore::open(&path).expect("open file-backed catalog");
        let r1 = store
            .commit_catalog_batch(
                &provider,
                "vod",
                vec![movie.clone()],
                freshness("persist-v1"),
            )
            .expect("commit catalog");
        store
            .commit_epg_batch(
                &provider,
                "2026-01-01",
                vec![show.clone()],
                freshness("persist-epg-v1"),
            )
            .expect("commit epg");

        assert_eq!(
            store.get_item(&provider, "vod", "m-ua-1").unwrap(),
            Some(movie.clone())
        );
        r1
    };

    {
        let reopened = SqliteCatalogStore::open(&path).expect("reopen file-backed catalog");
        assert_eq!(
            reopened.get_item(&provider, "vod", "m-ua-1").unwrap(),
            Some(movie.clone())
        );
        assert_eq!(reopened.list_items(&provider, "vod").unwrap(), vec![movie]);
        assert_eq!(
            reopened
                .list_epg(&provider, "chan-ua", "2026-01-01")
                .unwrap(),
            vec![show]
        );

        let hits = reopened
            .search("тіні забутих предків", 5)
            .expect("search after reopen");
        assert!(!hits.is_empty());
        assert_eq!(hits[0].id, "m-ua-1");

        let r_next = reopened
            .commit_catalog_batch(
                &provider,
                "live",
                vec![item(&provider, "c-2", MediaKind::LiveChannel, "Live Two")],
                freshness("persist-v2"),
            )
            .expect("subsequent commit after reopen");
        assert!(r_next.revision > r1.revision);
    }

    cleanup_db_files(&path);
}

#[test]
fn open_repairs_v2_backfill_when_migrations_already_applied() {
    use sqlite_core::{Migration, SqlValue, SqliteDb};

    const V1_AND_V2: &[Migration] = &[
        Migration {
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
        },
        Migration {
            version: 2,
            name: "catalog_sqlite_v2_fts5",
            sql: "
                ALTER TABLE catalog_items ADD COLUMN title_norm TEXT NOT NULL DEFAULT '';
                CREATE INDEX IF NOT EXISTS idx_catalog_items_item_id ON catalog_items (item_id);
                CREATE VIRTUAL TABLE IF NOT EXISTS catalog_items_fts USING fts5(
                    title_norm, tokenize='unicode61 remove_diacritics 0', prefix='2 3'
                );
            ",
        },
    ];

    let path = unique_db_path("crash-recovery-v2");
    cleanup_db_files(&path);

    let provider = ProviderId("provider-crash".to_owned());
    let kyiv = item(&provider, "ua-kyiv", MediaKind::Movie, "Київ вечірній");
    let solaris = item(&provider, "m-solaris", MediaKind::Movie, "Solaris 1972");
    let ghost = item(&provider, "ch-ghost", MediaKind::LiveChannel, "Ghost Channel");

    {
        let db = SqliteDb::open(&path).expect("open db");
        assert_eq!(db.run_migrations(&V1_AND_V2[..1]).expect("apply v1"), 1);

        db.with_transaction(|tx| {
            for (media, tombstoned) in [(&kyiv, 0_i64), (&solaris, 0_i64), (&ghost, 1_i64)] {
                let payload = serde_json::to_string(media).expect("encode MediaItem");
                tx.execute(
                    "INSERT INTO catalog_items (
                        provider, scope, item_id, title, payload_json, revision,
                        tombstoned, fetched_at_epoch_sec, ttl_sec, etag
                     ) VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, 1700000000, 300, 'v1');",
                    &[
                        SqlValue::Text(media.provider.0.clone()),
                        SqlValue::Text("vod".to_owned()),
                        SqlValue::Text(media.id.clone()),
                        SqlValue::Text(media.title.clone()),
                        SqlValue::Text(payload),
                        SqlValue::Integer(tombstoned),
                    ],
                )?;
            }
            Ok(())
        })
        .expect("insert v1 rows");

        // Simulate crash right after v2 migration commits, before backfill_v2_fts runs.
        assert_eq!(db.run_migrations(V1_AND_V2).expect("apply v2"), 1);
        assert_eq!(
            db.query_i64("SELECT COUNT(*) FROM catalog_items_fts;")
                .expect("count fts before open"),
            0
        );
        assert_eq!(
            db.query_i64("SELECT COUNT(*) FROM catalog_items WHERE title_norm = '';")
                .expect("count empty title_norm before open"),
            3
        );
    }

    // Subsequent open sees applied == 0 and must still repair title_norm and FTS rows.
    let store = SqliteCatalogStore::open(&path).expect("open after simulated crash");

    let kyiv_hits = store
        .search("київ вечірній", 10)
        .expect("search Ukrainian title after recovery");
    assert_eq!(kyiv_hits.len(), 1);
    assert_eq!(kyiv_hits[0].id, "ua-kyiv");
    assert_eq!(kyiv_hits[0].title, "Київ вечірній");

    let solaris_hits = store
        .search("solaris", 10)
        .expect("search ASCII title after recovery");
    assert_eq!(solaris_hits.len(), 1);
    assert_eq!(solaris_hits[0].id, "m-solaris");

    assert!(
        store
            .search("ghost", 10)
            .expect("search tombstoned title")
            .is_empty(),
        "tombstoned row must remain excluded from search"
    );

    drop(store);

    // Reopening again stays idempotent and keeps search results intact.
    let reopened = SqliteCatalogStore::open(&path).expect("reopen after recovery");
    assert_eq!(reopened.search("київ", 10).expect("reopen search").len(), 1);
    assert_eq!(
        reopened.search("solaris", 10).expect("reopen search").len(),
        1
    );

    drop(reopened);
    cleanup_db_files(&path);
}

#[test]
fn import_v1_sweettv_preserves_existing_v2_rows_and_newer_entries() {
    use sqlite_core::SqliteDb;

    let path = unique_db_path("v1-preserve-v2");
    cleanup_db_files(&path);

    {
        let db = SqliteDb::open(&path).expect("create v1 fixture db");
        db.with_transaction(|tx| {
            tx.execute(
                "CREATE TABLE channels (cid TEXT PRIMARY KEY, name TEXT NOT NULL, \
                 category_json TEXT NOT NULL DEFAULT '[]', updated_at INTEGER NOT NULL DEFAULT 0);",
                &[],
            )?;
            tx.execute(
                "CREATE TABLE titles (title_key TEXT PRIMARY KEY, kind TEXT NOT NULL, \
                 title TEXT NOT NULL, duration INTEGER NOT NULL DEFAULT 0, \
                 genres_json TEXT NOT NULL DEFAULT '[]', updated_at INTEGER NOT NULL DEFAULT 0);",
                &[],
            )?;
            tx.execute(
                "CREATE TABLE programmes (cid TEXT NOT NULL, epg_id TEXT NOT NULL, \
                 title TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', \
                 time_start INTEGER NOT NULL, time_stop INTEGER NOT NULL, \
                 day_key TEXT NOT NULL, updated_at INTEGER NOT NULL DEFAULT 0, \
                 PRIMARY KEY (cid, epg_id));",
                &[],
            )?;
            tx.execute(
                "INSERT INTO channels (cid, name, category_json, updated_at) \
                 VALUES ('ch-101', 'V1 Older Channel', '[\"News\"]', 1700000000);",
                &[],
            )?;
            tx.execute(
                "INSERT INTO channels (cid, name, category_json, updated_at) \
                 VALUES ('ch-102', 'V1 New Channel', '[\"Movies\"]', 1700000000);",
                &[],
            )?;
            tx.execute(
                "INSERT INTO titles (title_key, kind, title, duration, genres_json, updated_at) \
                 VALUES ('vod-1', 'movie', 'V1 Movie', 5400, '[\"Drama\"]', 1700000000);",
                &[],
            )?;
            tx.execute(
                "INSERT INTO programmes (cid, epg_id, title, description, time_start, time_stop, day_key, updated_at) \
                 VALUES ('ch-101', 'e1', 'V1 Show', 'desc', 1700000000, 1700003600, '2023-11-14', 1700000000);",
                &[],
            )?;
            Ok(())
        })
        .expect("seed v1 fixture");
    }

    let store = SqliteCatalogStore::open_in_memory().expect("open catalog store");
    let provider = ProviderId("sweettv".to_owned());
    let newer_freshness = FreshnessMeta {
        fetched_at_epoch_sec: 2_000_000_000,
        ttl_sec: 300,
        etag: Some("v2-newer".to_owned()),
    };

    store
        .commit_catalog_batch(
            &provider,
            "live",
            vec![
                item(&provider, "v2-only", MediaKind::LiveChannel, "V2 Only Channel"),
                item(&provider, "ch-101", MediaKind::LiveChannel, "V2 Newer Channel"),
            ],
            newer_freshness.clone(),
        )
        .expect("seed newer v2 live channels");
    store
        .commit_epg_batch(
            &provider,
            "2023-11-14",
            vec![epg("v2-only", "V2 Live Show", 1_700_000_000, 1_700_003_600)],
            newer_freshness,
        )
        .expect("seed v2 epg");

    let report = store.import_v1_sweettv(&path).expect("import v1 sweettv");
    assert_eq!(report.channels_imported, 2);
    assert_eq!(report.titles_imported, 1);
    assert_eq!(report.programmes_imported, 1);

    let v2_only = store
        .find_item_by_id("v2-only")
        .expect("lookup v2-only")
        .expect("v2-only must remain present after v1 import");
    assert_eq!(v2_only.title, "V2 Only Channel");

    let ch101 = store
        .find_item_by_id("ch-101")
        .expect("lookup ch-101")
        .expect("ch-101 must remain present");
    assert_eq!(
        ch101.title, "V2 Newer Channel",
        "older v1 row must not overwrite newer v2 row"
    );

    assert!(store.find_item_by_id("ch-102").expect("lookup ch-102").is_some());
    assert!(store.find_item_by_id("vod-1").expect("lookup vod-1").is_some());

    let v2_epg = store
        .list_epg(&provider, "v2-only", "2023-11-14")
        .expect("list v2-only epg");
    assert_eq!(v2_epg.len(), 1);
    assert_eq!(v2_epg[0].title, "V2 Live Show");

    let v1_epg = store
        .list_epg(&provider, "ch-101", "2023-11-14")
        .expect("list ch-101 epg");
    assert_eq!(v1_epg.len(), 1);
    assert_eq!(v1_epg[0].title, "V1 Show");

    cleanup_db_files(&path);
}

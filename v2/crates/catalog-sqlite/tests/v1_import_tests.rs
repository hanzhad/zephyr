//! Failing test-writer acceptance tests for D4 read-only idempotent V1 `sweettv.db` importer.
//!
//! Synthetic V1 fixtures are written strictly to unique temporary paths and never touch
//! `/var/lib/zephyr/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use catalog::CatalogReadPort;
use catalog_sqlite::{SqliteCatalogStore, V1ImportReport};
use contracts::data::{CatalogIngestPort, DataError, FreshnessMeta};
use contracts::provider::{DrmScheme, MediaItem, MediaKind, ProviderId};
use sqlite_core::SqliteDb;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

const V1_SWEETTV_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS channel_categories (
    cat_id INTEGER PRIMARY KEY,
    caption TEXT NOT NULL DEFAULT '',
    sort_order INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS channels (
    cid TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    number INTEGER NOT NULL DEFAULT 0,
    slug TEXT NOT NULL DEFAULT '',
    icon_url TEXT NOT NULL DEFAULT '',
    icon_v2_url TEXT NOT NULL DEFAULT '',
    banner_url TEXT NOT NULL DEFAULT '',
    catchup INTEGER NOT NULL DEFAULT 0,
    catchup_duration INTEGER NOT NULL DEFAULT 0,
    epg_days_future INTEGER NOT NULL DEFAULT 3,
    available INTEGER NOT NULL DEFAULT 1,
    is_fast_channel INTEGER NOT NULL DEFAULT 0,
    quality INTEGER NOT NULL DEFAULT 0,
    category_json TEXT NOT NULL DEFAULT '[]',
    updated_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS titles (
    title_key TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    subtitle TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    poster TEXT NOT NULL DEFAULT '',
    banner TEXT NOT NULL DEFAULT '',
    wide_art TEXT NOT NULL DEFAULT '',
    year INTEGER NOT NULL DEFAULT 0,
    duration INTEGER NOT NULL DEFAULT 0,
    imdb REAL NOT NULL DEFAULT 0.0,
    age_rating TEXT NOT NULL DEFAULT '',
    genres_json TEXT NOT NULL DEFAULT '[]',
    genre_names_json TEXT NOT NULL DEFAULT '[]',
    countries_json TEXT NOT NULL DEFAULT '[]',
    seasons_meta_json TEXT NOT NULL DEFAULT '[]',
    owner_id INTEGER NOT NULL DEFAULT 0,
    released INTEGER NOT NULL DEFAULT 1,
    vod_url TEXT NOT NULL DEFAULT '',
    seasons_count INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS programmes (
    cid TEXT NOT NULL,
    epg_id TEXT NOT NULL,
    title TEXT NOT NULL,
    base_title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    show_id TEXT NOT NULL DEFAULT '',
    season_num INTEGER NOT NULL DEFAULT 0,
    episode_num INTEGER NOT NULL DEFAULT 0,
    time_start INTEGER NOT NULL,
    time_stop INTEGER NOT NULL,
    day_key TEXT NOT NULL,
    image_url TEXT NOT NULL DEFAULT '',
    preview_url TEXT NOT NULL DEFAULT '',
    can_archive INTEGER NOT NULL DEFAULT 0,
    available INTEGER NOT NULL DEFAULT 1,
    source TEXT NOT NULL DEFAULT 'epg',
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (cid, epg_id)
);
"#;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after UNIX_EPOCH")
            .as_nanos();
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!(
            "zephyr_d4_catalog_{label}_{pid}_{nanos}_{seq}"
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct FileSnapshot {
    bytes: Vec<u8>,
    mtime: SystemTime,
}

fn snapshot_file(path: &Path) -> FileSnapshot {
    let bytes = fs::read(path).expect("read fixture bytes");
    let mtime = fs::metadata(path)
        .expect("stat fixture")
        .modified()
        .expect("fixture mtime");
    FileSnapshot { bytes, mtime }
}

fn assert_file_unchanged(path: &Path, before: &FileSnapshot) {
    let after = snapshot_file(path);
    assert_eq!(after.bytes, before.bytes, "V1 source DB bytes were mutated");
    assert_eq!(after.mtime, before.mtime, "V1 source DB mtime was mutated");
    assert!(
        !path.with_file_name(format!(
            "{}-wal",
            path.file_name().expect("file name").to_string_lossy()
        ))
        .exists(),
        "read-only V1 import must not create a -wal sidecar"
    );
    assert!(
        !path.with_file_name(format!(
            "{}-shm",
            path.file_name().expect("file name").to_string_lossy()
        ))
        .exists(),
        "read-only V1 import must not create a -shm sidecar"
    );
}

fn create_v1_sweettv_fixture(path: &Path) {
    let db = SqliteDb::open(path).expect("open synthetic v1 sweettv.db");
    db.with_transaction(|tx| {
        tx.execute_batch(V1_SWEETTV_SCHEMA)?;
        tx.execute_batch(
            "
            INSERT INTO channel_categories (cat_id, caption, sort_order) VALUES
                (1, 'News', 1),
                (2, 'Cinema', 2);
            INSERT INTO channels (cid, name, number, slug, icon_url, category_json, updated_at) VALUES
                ('ch-101', 'Alpha News HD', 1, 'alpha-news', 'https://img.example/ch101.png', '[\"News\"]', 1700000100),
                ('ch-102', 'Кино Премьера', 2, 'kino-premiera', 'https://img.example/ch102.png', '[\"Cinema\"]', 1700000200);
            INSERT INTO titles (title_key, kind, title, duration, poster, updated_at) VALUES
                ('vod-501', 'movie', 'Distant Horizon', 5400, 'https://img.example/vod501.jpg', 1700000300);
            INSERT INTO programmes (cid, epg_id, title, base_title, description, time_start, time_stop, day_key, updated_at) VALUES
                ('ch-101', 'epg-1', 'Morning Briefing', 'Morning Briefing', 'Top stories', 1700006400, 1700010000, '2023-11-14', 1700000100),
                ('ch-102', 'epg-2', 'Ночной Сеанс', 'Ночной Сеанс', 'Классика кино', 1700010000, 1700017200, '2023-11-14', 1700000200);
            ",
        )?;
        Ok(())
    })
    .expect("seed v1 sweettv.db");
    let _ = db
        .query_i64("PRAGMA wal_checkpoint(TRUNCATE);")
        .expect("checkpoint v1 sweettv.db");
    drop(db);

    // Ensure no WAL/SHM sidecars remain before snapshotting read-only expectations.
    let _ = fs::remove_file(path.with_file_name("sweettv.db-wal"));
    let _ = fs::remove_file(path.with_file_name("sweettv.db-shm"));
}

fn seed_existing_v2_item(store: &SqliteCatalogStore) {
    let provider = ProviderId("existing".to_owned());
    store
        .commit_catalog_batch(
            &provider,
            "live",
            vec![MediaItem {
                id: "keep-me".to_owned(),
                provider: provider.clone(),
                kind: MediaKind::LiveChannel,
                title: "Existing V2 Channel".to_owned(),
                category: Some("General".to_owned()),
                poster_asset: None,
                duration_sec: None,
                drm_scheme: DrmScheme::None,
            }],
            FreshnessMeta {
                fetched_at_epoch_sec: 1_700_000_999,
                ttl_sec: 300,
                etag: None,
            },
        )
        .expect("seed existing v2 item");
}

#[test]
fn import_v1_sweettv_reads_source_read_only_and_imports_catalog_and_epg() {
    let dir = TempDir::new("readonly");
    let v1_path = dir.path().join("sweettv.db");
    create_v1_sweettv_fixture(&v1_path);
    let before = snapshot_file(&v1_path);

    let store = SqliteCatalogStore::open_in_memory().expect("open catalog store");
    let report: V1ImportReport = store
        .import_v1_sweettv(&v1_path)
        .expect("import v1 sweettv.db");

    assert_eq!(report.channels_imported, 2);
    assert_eq!(report.titles_imported, 1);
    assert_eq!(report.programmes_imported, 2);

    let ch1 = store
        .find_item_by_id("ch-101")
        .expect("lookup ch-101")
        .expect("ch-101 should be imported");
    assert_eq!(ch1.title, "Alpha News HD");
    assert_eq!(ch1.kind, MediaKind::LiveChannel);

    let ch2 = store
        .find_item_by_id("ch-102")
        .expect("lookup ch-102")
        .expect("ch-102 should be imported");
    assert_eq!(ch2.title, "Кино Премьера");

    let vod = store
        .find_item_by_id("vod-501")
        .expect("lookup vod-501")
        .expect("vod-501 should be imported");
    assert_eq!(vod.title, "Distant Horizon");
    assert_eq!(vod.duration_sec, Some(5400));

    let epg_hits = store
        .list_epg(&ch1.provider, "ch-101", "2023-11-14")
        .expect("list epg for ch-101");
    assert_eq!(epg_hits.len(), 1);
    assert_eq!(epg_hits[0].title, "Morning Briefing");

    let search_hits = store.search("Кино", 10).expect("unicode search");
    assert!(
        search_hits.iter().any(|h| h.id == "ch-102"),
        "imported Unicode channel title should be indexed for search"
    );

    assert_file_unchanged(&v1_path, &before);
}

#[test]
fn import_v1_sweettv_is_idempotent_on_repeated_runs() {
    let dir = TempDir::new("idempotent");
    let v1_path = dir.path().join("sweettv.db");
    create_v1_sweettv_fixture(&v1_path);
    let before = snapshot_file(&v1_path);

    let store = SqliteCatalogStore::open_in_memory().expect("open catalog store");
    let first = store
        .import_v1_sweettv(&v1_path)
        .expect("first v1 import");
    assert_eq!(first.channels_imported, 2);
    assert_eq!(first.titles_imported, 1);
    assert_eq!(first.programmes_imported, 2);

    let second = store
        .import_v1_sweettv(&v1_path)
        .expect("second v1 import");
    assert_eq!(second.channels_imported, 2);
    assert_eq!(second.titles_imported, 1);
    assert_eq!(second.programmes_imported, 2);

    let hits = store.search("Alpha News", 10).expect("search after re-import");
    let ch101_count = hits.iter().filter(|h| h.id == "ch-101").count();
    assert_eq!(ch101_count, 1, "re-import must not duplicate catalog items");

    let ch1 = store
        .find_item_by_id("ch-101")
        .expect("lookup ch-101")
        .expect("ch-101 present");
    let epg_hits = store
        .list_epg(&ch1.provider, "ch-101", "2023-11-14")
        .expect("list epg after re-import");
    assert_eq!(epg_hits.len(), 1, "re-import must not duplicate EPG entries");

    assert_file_unchanged(&v1_path, &before);
}

#[test]
fn import_v1_sweettv_missing_source_returns_not_found_without_creating_or_mutating() {
    let dir = TempDir::new("missing");
    let missing_path = dir.path().join("does_not_exist_sweettv.db");
    assert!(!missing_path.exists());

    let store = SqliteCatalogStore::open_in_memory().expect("open catalog store");
    seed_existing_v2_item(&store);

    let err = store
        .import_v1_sweettv(&missing_path)
        .expect_err("missing sweettv.db must return typed error");
    assert!(
        matches!(err, DataError::NotFound { .. }),
        "expected DataError::NotFound, got {err:?}"
    );
    assert!(
        !missing_path.exists(),
        "missing V1 DB path must never be created"
    );

    let preserved = store
        .find_item_by_id("keep-me")
        .expect("lookup existing item")
        .expect("existing V2 item must remain intact");
    assert_eq!(preserved.title, "Existing V2 Channel");
}

#[test]
fn import_v1_sweettv_corrupt_source_returns_storage_error_without_mutating() {
    let dir = TempDir::new("corrupt");
    let corrupt_path = dir.path().join("sweettv.db");
    fs::write(&corrupt_path, b"not-a-valid-sqlite-database-header").expect("write corrupt fixture");
    let before = snapshot_file(&corrupt_path);

    let store = SqliteCatalogStore::open_in_memory().expect("open catalog store");
    seed_existing_v2_item(&store);

    let err = store
        .import_v1_sweettv(&corrupt_path)
        .expect_err("corrupt sweettv.db must return typed error");
    assert!(
        matches!(err, DataError::Storage { .. }),
        "expected DataError::Storage, got {err:?}"
    );

    assert_file_unchanged(&corrupt_path, &before);
    let preserved = store
        .find_item_by_id("keep-me")
        .expect("lookup existing item")
        .expect("existing V2 item must remain intact");
    assert_eq!(preserved.title, "Existing V2 Channel");
}

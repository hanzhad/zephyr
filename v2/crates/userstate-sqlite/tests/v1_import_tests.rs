//! Failing test-writer acceptance tests for D4 read-only idempotent V1 `state.db` and
//! `quick_resume.db` importers.
//!
//! Synthetic V1 fixtures are written strictly to unique temporary paths and never touch
//! `/var/lib/zephyr/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use contracts::data::{DataError, UserStatePort, WatchProgress};
use sqlite_core::SqliteDb;
use userstate_sqlite::{SqliteUserStateStore, V1QuickResumeImportReport, V1StateImportReport};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

const V1_STATE_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS resume (
    media_key TEXT PRIMARY KEY,
    app TEXT NOT NULL,
    pos INTEGER NOT NULL,
    total INTEGER NOT NULL,
    done INTEGER NOT NULL,
    updated_at REAL NOT NULL,
    meta_json TEXT NOT NULL DEFAULT '{}'
);
CREATE TABLE IF NOT EXISTS favourites (
    fav_key TEXT PRIMARY KEY,
    app TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    thumb TEXT NOT NULL DEFAULT '',
    meta_json TEXT NOT NULL DEFAULT '{}',
    added_at REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS app_recent (
    app_id TEXT PRIMARY KEY,
    launched_at REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS prefs (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

const V1_QUICK_RESUME_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS quick_resume_capsules (
    app_id TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    schema_v INTEGER NOT NULL,
    payload BLOB NOT NULL,
    thumbnail_webp BLOB,
    size_bytes INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (app_id, profile_id)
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
            "zephyr_d4_userstate_{label}_{pid}_{nanos}_{seq}"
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
    let fname = path.file_name().expect("file name").to_string_lossy();
    assert!(
        !path.with_file_name(format!("{fname}-wal")).exists(),
        "read-only V1 import must not create a -wal sidecar"
    );
    assert!(
        !path.with_file_name(format!("{fname}-shm")).exists(),
        "read-only V1 import must not create a -shm sidecar"
    );
}

fn remove_sidecars(path: &Path) {
    let fname = path.file_name().expect("file name").to_string_lossy();
    let _ = fs::remove_file(path.with_file_name(format!("{fname}-wal")));
    let _ = fs::remove_file(path.with_file_name(format!("{fname}-shm")));
}

fn create_v1_state_fixture(path: &Path) {
    let db = SqliteDb::open(path).expect("open synthetic v1 state.db");
    db.with_transaction(|tx| {
        tx.execute_batch(V1_STATE_SCHEMA)?;
        tx.execute_batch(
            "
            INSERT INTO resume (media_key, app, pos, total, done, updated_at, meta_json) VALUES
                ('movie-1', 'sweettv', 300, 3600, 0, 1500.0, '{}'),
                ('movie-2', 'sweettv', 600, 7200, 0, 2500.0, '{}');
            INSERT INTO favourites (fav_key, app, title, thumb, meta_json, added_at) VALUES
                ('fav-10', 'sweettv', 'Favorite Channel', '', '{}', 1700.0),
                ('fav-20', 'youtube', 'Favorite Video', '', '{}', 1800.0);
            INSERT INTO app_recent (app_id, launched_at) VALUES
                ('sweettv', 1900.0),
                ('youtube', 1850.0);
            INSERT INTO prefs (key, value) VALUES
                ('locale', 'uk'),
                ('subtitle_lang', 'en');
            ",
        )?;
        Ok(())
    })
    .expect("seed v1 state.db");
    let _ = db
        .query_i64("PRAGMA wal_checkpoint(TRUNCATE);")
        .expect("checkpoint v1 state.db");
    drop(db);
    remove_sidecars(path);
}

fn create_v1_quick_resume_fixture(path: &Path, rows_sql: &str) {
    let db = SqliteDb::open(path).expect("open synthetic v1 quick_resume.db");
    db.with_transaction(|tx| {
        tx.execute_batch(V1_QUICK_RESUME_SCHEMA)?;
        tx.execute_batch(rows_sql)?;
        Ok(())
    })
    .expect("seed v1 quick_resume.db");
    let _ = db
        .query_i64("PRAGMA wal_checkpoint(TRUNCATE);")
        .expect("checkpoint v1 quick_resume.db");
    drop(db);
    remove_sidecars(path);
}

fn seed_existing_v2_state(store: &SqliteUserStateStore) {
    store
        .upsert_watch_progress(
            WatchProgress {
                media_id: "movie-1".to_owned(),
                position_sec: 900,
                duration_sec: Some(3600),
                updated_at_epoch_sec: 2_000,
            },
            true,
        )
        .expect("seed movie-1");
    store.set_favorite("existing-fav", true).expect("seed existing fav");
    store.set_setting("existing_key", "existing_val").expect("seed existing setting");
}

#[test]
fn import_v1_state_reads_source_read_only_and_imports_all_tables() {
    let dir = TempDir::new("state_readonly");
    let v1_path = dir.path().join("state.db");
    create_v1_state_fixture(&v1_path);
    let before = snapshot_file(&v1_path);

    let store = SqliteUserStateStore::open_in_memory().expect("open userstate store");
    let report: V1StateImportReport = store
        .import_v1_state(&v1_path)
        .expect("import v1 state.db");

    assert_eq!(report.resume_imported, 2);
    assert_eq!(report.resume_skipped_older, 0);
    assert_eq!(report.favorites_imported, 2);
    assert_eq!(report.recent_imported, 2);
    assert_eq!(report.prefs_imported, 2);

    let p1 = store
        .get_watch_progress("movie-1")
        .expect("get movie-1")
        .expect("movie-1 imported");
    assert_eq!(p1.position_sec, 300);
    assert_eq!(p1.duration_sec, Some(3600));
    assert_eq!(p1.updated_at_epoch_sec, 1_500);

    assert!(store.is_favorite("fav-10").expect("check fav-10"));
    assert!(store.is_favorite("fav-20").expect("check fav-20"));
    assert_eq!(
        store.list_recent(5).expect("list recent"),
        vec!["sweettv".to_owned(), "youtube".to_owned()]
    );
    assert_eq!(
        store.get_setting("locale").expect("get locale"),
        Some("uk".to_owned())
    );
    assert_eq!(
        store.get_setting("subtitle_lang").expect("get subtitle_lang"),
        Some("en".to_owned())
    );

    assert_file_unchanged(&v1_path, &before);
}

#[test]
fn import_v1_state_is_idempotent_on_repeated_runs() {
    let dir = TempDir::new("state_idempotent");
    let v1_path = dir.path().join("state.db");
    create_v1_state_fixture(&v1_path);
    let before = snapshot_file(&v1_path);

    let store = SqliteUserStateStore::open_in_memory().expect("open userstate store");
    let first = store
        .import_v1_state(&v1_path)
        .expect("first state import");
    assert_eq!(first.resume_imported, 2);

    let second = store
        .import_v1_state(&v1_path)
        .expect("second state import");
    assert_eq!(second.resume_imported, 0);
    assert_eq!(second.resume_skipped_older, 2);

    assert_eq!(
        store.list_favorites().expect("list favorites").len(),
        2,
        "re-import must not duplicate favorites"
    );
    assert_eq!(
        store.list_recent(10).expect("list recent").len(),
        2,
        "re-import must not duplicate recent items"
    );
    assert_eq!(
        store.get_setting("locale").expect("get locale"),
        Some("uk".to_owned())
    );

    assert_file_unchanged(&v1_path, &before);
}

#[test]
fn import_v1_state_preserves_newer_v2_progress_and_overwrites_older() {
    let dir = TempDir::new("state_merge");
    let v1_path = dir.path().join("state.db");
    create_v1_state_fixture(&v1_path);
    let before = snapshot_file(&v1_path);

    let store = SqliteUserStateStore::open_in_memory().expect("open userstate store");
    // Newer than V1 (2000 > 1500): must be preserved.
    store
        .upsert_watch_progress(
            WatchProgress {
                media_id: "movie-1".to_owned(),
                position_sec: 900,
                duration_sec: Some(3600),
                updated_at_epoch_sec: 2_000,
            },
            true,
        )
        .expect("seed newer movie-1");
    // Older than V1 (1000 < 2500): must be updated from V1.
    store
        .upsert_watch_progress(
            WatchProgress {
                media_id: "movie-2".to_owned(),
                position_sec: 120,
                duration_sec: Some(7200),
                updated_at_epoch_sec: 1_000,
            },
            true,
        )
        .expect("seed older movie-2");

    let report = store
        .import_v1_state(&v1_path)
        .expect("merge import v1 state.db");
    assert_eq!(report.resume_skipped_older, 1);
    assert_eq!(report.resume_imported, 1);

    let m1 = store
        .get_watch_progress("movie-1")
        .expect("get movie-1")
        .expect("movie-1 exists");
    assert_eq!(m1.position_sec, 900);
    assert_eq!(m1.updated_at_epoch_sec, 2_000);

    let m2 = store
        .get_watch_progress("movie-2")
        .expect("get movie-2")
        .expect("movie-2 exists");
    assert_eq!(m2.position_sec, 600);
    assert_eq!(m2.updated_at_epoch_sec, 2_500);

    assert_file_unchanged(&v1_path, &before);
}

#[test]
fn import_v1_state_missing_and_corrupt_sources_return_typed_errors_without_mutating() {
    let dir = TempDir::new("state_errors");
    let missing_path = dir.path().join("missing_state.db");
    let corrupt_path = dir.path().join("corrupt_state.db");
    fs::write(&corrupt_path, b"corrupt-state-db-bytes").expect("write corrupt state.db");
    let corrupt_before = snapshot_file(&corrupt_path);

    let store = SqliteUserStateStore::open_in_memory().expect("open userstate store");
    seed_existing_v2_state(&store);

    let missing_err = store
        .import_v1_state(&missing_path)
        .expect_err("missing state.db must fail");
    assert!(
        matches!(missing_err, DataError::NotFound { .. }),
        "expected DataError::NotFound, got {missing_err:?}"
    );
    assert!(!missing_path.exists(), "missing state.db must not be created");

    let corrupt_err = store
        .import_v1_state(&corrupt_path)
        .expect_err("corrupt state.db must fail");
    assert!(
        matches!(corrupt_err, DataError::Storage { .. }),
        "expected DataError::Storage, got {corrupt_err:?}"
    );
    assert_file_unchanged(&corrupt_path, &corrupt_before);

    // Existing V2 state must be untouched after both errors.
    let m1 = store
        .get_watch_progress("movie-1")
        .expect("get movie-1")
        .expect("movie-1 preserved");
    assert_eq!(m1.position_sec, 900);
    assert!(store.is_favorite("existing-fav").expect("check existing-fav"));
    assert_eq!(
        store.get_setting("existing_key").expect("get existing_key"),
        Some("existing_val".to_owned())
    );
}

#[test]
fn import_v1_quick_resume_reads_source_read_only_is_idempotent_and_preserves_newer() {
    let dir = TempDir::new("qr_readonly");
    let initial_path = dir.path().join("quick_resume.db");
    create_v1_quick_resume_fixture(
        &initial_path,
        "
        INSERT INTO quick_resume_capsules (app_id, profile_id, schema_v, payload, thumbnail_webp, size_bytes, updated_at_ms) VALUES
            ('sweettv', 'default', 1, X'010203', NULL, 3, 2000),
            ('youtube', 'default', 1, X'0405', NULL, 2, 1000);
        ",
    );
    let initial_before = snapshot_file(&initial_path);

    let store = SqliteUserStateStore::open_in_memory().expect("open userstate store");
    let first: V1QuickResumeImportReport = store
        .import_v1_quick_resume(&initial_path)
        .expect("first quick_resume import");
    assert_eq!(first.capsules_imported, 2);
    assert_eq!(first.capsules_skipped_older, 0);
    assert_file_unchanged(&initial_path, &initial_before);

    let second = store
        .import_v1_quick_resume(&initial_path)
        .expect("second quick_resume import");
    assert_eq!(second.capsules_imported, 0);
    assert_eq!(second.capsules_skipped_older, 2);
    assert_file_unchanged(&initial_path, &initial_before);

    let mixed_path = dir.path().join("quick_resume_mixed.db");
    create_v1_quick_resume_fixture(
        &mixed_path,
        "
        INSERT INTO quick_resume_capsules (app_id, profile_id, schema_v, payload, thumbnail_webp, size_bytes, updated_at_ms) VALUES
            ('sweettv', 'default', 1, X'AABB', NULL, 2, 1500),
            ('youtube', 'default', 1, X'CCDD', NULL, 2, 3000);
        ",
    );
    let mixed_before = snapshot_file(&mixed_path);

    let third = store
        .import_v1_quick_resume(&mixed_path)
        .expect("mixed timestamp quick_resume import");
    assert_eq!(third.capsules_skipped_older, 1);
    assert_eq!(third.capsules_imported, 1);
    assert_file_unchanged(&mixed_path, &mixed_before);
}

#[test]
fn import_v1_quick_resume_missing_and_corrupt_sources_return_typed_errors_without_mutating() {
    let dir = TempDir::new("qr_errors");
    let missing_path = dir.path().join("missing_quick_resume.db");
    let corrupt_path = dir.path().join("corrupt_quick_resume.db");
    fs::write(&corrupt_path, b"corrupt-quick-resume-bytes").expect("write corrupt quick_resume.db");
    let corrupt_before = snapshot_file(&corrupt_path);

    let store = SqliteUserStateStore::open_in_memory().expect("open userstate store");
    seed_existing_v2_state(&store);

    let missing_err = store
        .import_v1_quick_resume(&missing_path)
        .expect_err("missing quick_resume.db must fail");
    assert!(
        matches!(missing_err, DataError::NotFound { .. }),
        "expected DataError::NotFound, got {missing_err:?}"
    );
    assert!(
        !missing_path.exists(),
        "missing quick_resume.db must not be created"
    );

    let corrupt_err = store
        .import_v1_quick_resume(&corrupt_path)
        .expect_err("corrupt quick_resume.db must fail");
    assert!(
        matches!(corrupt_err, DataError::Storage { .. }),
        "expected DataError::Storage, got {corrupt_err:?}"
    );
    assert_file_unchanged(&corrupt_path, &corrupt_before);

    assert_eq!(
        store.get_setting("existing_key").expect("get existing_key"),
        Some("existing_val".to_owned())
    );
}

//! Acceptance tests for the SQLite-backed `SqliteUserStateStore` (`userstate-sqlite`).
//!
//! Covers `contracts::data::UserStatePort` (watch progress and preferred audio device)
//! as well as persisted favorites, recent items, and key-value settings across both
//! in-memory and file-backed (`sqlite-core`) database handles.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use contracts::common::DeviceId;
use contracts::data::{UserStatePort, WatchProgress};
use ct_kernel_data::verify_user_state_progress_and_audio_pref;
use sqlite_core::SqliteDb;
use userstate_sqlite::SqliteUserStateStore;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDbFile {
    path: PathBuf,
}

impl TempDbFile {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after UNIX_EPOCH")
            .as_nanos();
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!(
            "zephyr_userstate_sqlite_{label}_{pid}_{nanos}_{seq}.db"
        ));
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDbFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(self.path.with_extension("db-wal"));
        let _ = std::fs::remove_file(self.path.with_extension("db-shm"));
    }
}

#[test]
fn in_memory_passes_kernel_data_contract() {
    let store = SqliteUserStateStore::open_in_memory()
        .expect("open_in_memory must succeed via sqlite-core");
    verify_user_state_progress_and_audio_pref(&store);
}

#[test]
fn watch_progress_persists_across_reopen_and_updates_cleanly() {
    let db = TempDbFile::new("watch_progress");

    let first_a = WatchProgress {
        media_id: "movie-a".to_owned(),
        position_sec: 45,
        duration_sec: Some(1_800),
        updated_at_epoch_sec: 1_700_000_001,
    };
    let item_b = WatchProgress {
        media_id: "movie-b".to_owned(),
        position_sec: 300,
        duration_sec: Some(5_400),
        updated_at_epoch_sec: 1_700_000_002,
    };

    {
        let store = SqliteUserStateStore::open(db.path()).expect("open temp db");
        assert_eq!(
            store
                .get_watch_progress("movie-a")
                .expect("missing media_id lookup must succeed"),
            None
        );

        store
            .upsert_watch_progress(first_a.clone(), false)
            .expect("initial upsert with flush=false must succeed");
        store
            .upsert_watch_progress(item_b.clone(), true)
            .expect("second upsert with flush=true must succeed");
    }

    let overwritten_a = WatchProgress {
        media_id: "movie-a".to_owned(),
        position_sec: 1_200,
        duration_sec: None,
        updated_at_epoch_sec: 1_700_000_500,
    };

    {
        let store = SqliteUserStateStore::open(db.path()).expect("reopen temp db");
        assert_eq!(
            store
                .get_watch_progress("movie-a")
                .expect("read movie-a after reopen"),
            Some(first_a)
        );
        assert_eq!(
            store
                .get_watch_progress("movie-b")
                .expect("read movie-b after reopen"),
            Some(item_b.clone())
        );

        store
            .upsert_watch_progress(overwritten_a.clone(), true)
            .expect("overwrite upsert must succeed");
    }

    let store = SqliteUserStateStore::open(db.path()).expect("reopen temp db after overwrite");
    assert_eq!(
        store
            .get_watch_progress("movie-a")
            .expect("read overwritten movie-a after reopen"),
        Some(overwritten_a)
    );
    assert_eq!(
        store
            .get_watch_progress("movie-b")
            .expect("movie-b must remain untouched after movie-a overwrite"),
        Some(item_b)
    );
}

#[test]
fn preferred_audio_device_persists_replaces_and_clears_across_reopen() {
    let db = TempDbFile::new("audio_pref");
    let hdmi = DeviceId("hdmi:0".to_owned());
    let bt = DeviceId("bt:aa:bb:cc:dd:ee:ff".to_owned());

    {
        let store = SqliteUserStateStore::open(db.path()).expect("open temp db");
        assert_eq!(
            store
                .preferred_audio_device()
                .expect("initial preferred_audio_device"),
            None
        );
        store
            .set_preferred_audio_device(Some(hdmi.clone()))
            .expect("set hdmi device");
    }

    {
        let store = SqliteUserStateStore::open(db.path()).expect("reopen after setting hdmi");
        assert_eq!(
            store
                .preferred_audio_device()
                .expect("read persisted hdmi device"),
            Some(hdmi)
        );
        store
            .set_preferred_audio_device(Some(bt.clone()))
            .expect("replace with bt device");
    }

    {
        let store = SqliteUserStateStore::open(db.path()).expect("reopen after replacing with bt");
        assert_eq!(
            store
                .preferred_audio_device()
                .expect("read persisted bt device"),
            Some(bt)
        );
        store
            .set_preferred_audio_device(None)
            .expect("clear preferred audio device");
    }

    let store = SqliteUserStateStore::open(db.path()).expect("reopen after clearing device");
    assert_eq!(
        store
            .preferred_audio_device()
            .expect("read cleared device"),
        None
    );
}

#[test]
fn favorites_persist_deduplicate_and_remove_across_reopen() {
    let db = TempDbFile::new("favorites");

    {
        let store = SqliteUserStateStore::open(db.path()).expect("open temp db");
        assert!(
            !store.is_favorite("chan-1").expect("is_favorite on empty store"),
            "missing favorite must return false"
        );
        assert!(
            store
                .list_favorites()
                .expect("list_favorites on empty store")
                .is_empty(),
            "empty store must have no favorites"
        );

        store
            .set_favorite("chan-1", true)
            .expect("add chan-1 favorite");
        store
            .set_favorite("chan-1", true)
            .expect("duplicate add chan-1 favorite must succeed");
        store
            .set_favorite("movie-2", true)
            .expect("add movie-2 favorite");
    }

    {
        let store = SqliteUserStateStore::open(db.path()).expect("reopen after adding favorites");
        assert!(store.is_favorite("chan-1").expect("chan-1 is favorite"));
        assert!(store.is_favorite("movie-2").expect("movie-2 is favorite"));
        assert!(!store.is_favorite("unknown").expect("unknown not favorite"));

        let mut favs = store.list_favorites().expect("list favorites after reopen");
        favs.sort();
        assert_eq!(favs, vec!["chan-1".to_owned(), "movie-2".to_owned()]);

        store
            .set_favorite("chan-1", false)
            .expect("remove chan-1 favorite");
    }

    let store = SqliteUserStateStore::open(db.path()).expect("reopen after removing favorite");
    assert!(!store.is_favorite("chan-1").expect("chan-1 removed"));
    assert!(store.is_favorite("movie-2").expect("movie-2 kept"));
    assert_eq!(
        store.list_favorites().expect("list remaining favorites"),
        vec!["movie-2".to_owned()]
    );
}

#[test]
fn recent_items_persist_reorder_and_delete_across_reopen() {
    let db = TempDbFile::new("recent");

    {
        let store = SqliteUserStateStore::open(db.path()).expect("open temp db");
        assert!(
            store
                .list_recent(10)
                .expect("list_recent on empty store")
                .is_empty()
        );

        store
            .record_recent("movie-1", 1_700_000_001)
            .expect("record movie-1");
        store
            .record_recent("chan-2", 1_700_000_002)
            .expect("record chan-2");
        assert_eq!(
            store.list_recent(10).expect("list recent ordered desc"),
            vec!["chan-2".to_owned(), "movie-1".to_owned()]
        );

        store
            .record_recent("movie-1", 1_700_000_010)
            .expect("re-record movie-1 with newer timestamp");
        assert_eq!(
            store.list_recent(10).expect("movie-1 must move to front"),
            vec!["movie-1".to_owned(), "chan-2".to_owned()]
        );
        assert_eq!(
            store.list_recent(1).expect("limit must be respected"),
            vec!["movie-1".to_owned()]
        );
    }

    {
        let store = SqliteUserStateStore::open(db.path()).expect("reopen after recording recents");
        assert_eq!(
            store.list_recent(10).expect("list recent after reopen"),
            vec!["movie-1".to_owned(), "chan-2".to_owned()]
        );

        store
            .remove_recent("movie-1")
            .expect("remove movie-1 from recents");
    }

    let store = SqliteUserStateStore::open(db.path()).expect("reopen after removing recent");
    assert_eq!(
        store.list_recent(10).expect("remaining recent item"),
        vec!["chan-2".to_owned()]
    );
}

#[test]
fn settings_persist_update_and_delete_across_reopen() {
    let db = TempDbFile::new("settings");

    {
        let store = SqliteUserStateStore::open(db.path()).expect("open temp db");
        assert_eq!(
            store.get_setting("theme").expect("missing setting"),
            None
        );

        store
            .set_setting("theme", "dark")
            .expect("set theme setting");
        store
            .set_setting("locale", "uk")
            .expect("set locale setting");
    }

    {
        let store = SqliteUserStateStore::open(db.path()).expect("reopen after setting values");
        assert_eq!(
            store.get_setting("theme").expect("read theme"),
            Some("dark".to_owned())
        );
        assert_eq!(
            store.get_setting("locale").expect("read locale"),
            Some("uk".to_owned())
        );

        store
            .set_setting("theme", "midnight")
            .expect("update theme setting");
        store
            .delete_setting("locale")
            .expect("delete locale setting");
        store
            .delete_setting("nonexistent")
            .expect("deleting missing setting must succeed cleanly");
    }

    let store = SqliteUserStateStore::open(db.path()).expect("reopen after update/delete");
    assert_eq!(
        store.get_setting("theme").expect("read updated theme"),
        Some("midnight".to_owned())
    );
    assert_eq!(
        store.get_setting("locale").expect("read deleted locale"),
        None
    );
}

#[test]
fn import_v1_state_preserves_existing_v2_settings() {
    let v1_db = TempDbFile::new("v1_prefs_preserve");
    {
        let db = SqliteDb::open(v1_db.path()).expect("open synthetic v1 state.db");
        db.with_transaction(|tx| {
            tx.execute_batch(
                "CREATE TABLE resume (media_key TEXT PRIMARY KEY, app TEXT NOT NULL, pos INTEGER NOT NULL, total INTEGER NOT NULL, done INTEGER NOT NULL, updated_at REAL NOT NULL, meta_json TEXT NOT NULL DEFAULT '{}');
                 CREATE TABLE favourites (fav_key TEXT PRIMARY KEY, app TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', thumb TEXT NOT NULL DEFAULT '', meta_json TEXT NOT NULL DEFAULT '{}', added_at REAL NOT NULL);
                 CREATE TABLE app_recent (app_id TEXT PRIMARY KEY, launched_at REAL NOT NULL);
                 CREATE TABLE prefs (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 INSERT INTO prefs (key, value) VALUES ('theme', 'v1-light');",
            )
        })
        .expect("seed v1 state.db");
        let _ = db
            .query_i64("PRAGMA wal_checkpoint(TRUNCATE);")
            .expect("checkpoint v1 state.db");
    }

    let store = SqliteUserStateStore::open_in_memory().expect("open userstate store");
    store
        .set_setting("theme", "v2-dark")
        .expect("seed v2 theme setting");

    let report = store
        .import_v1_state(v1_db.path())
        .expect("import v1 state.db");
    assert_eq!(report.prefs_imported, 0);
    assert_eq!(
        store.get_setting("theme").expect("read theme after import"),
        Some("v2-dark".to_owned())
    );
}

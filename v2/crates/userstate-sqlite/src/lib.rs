//! SQLite-backed user state store implementing [`contracts::data::UserStatePort`].
//!
//! Uses [`sqlite_core::SqliteDb`] exclusively (Law 3: no direct `rusqlite` dependency).

use std::path::Path;

use contracts::common::DeviceId;
use contracts::data::{DataError, UserStatePort, WatchProgress};
use sqlite_core::{Migration, SqliteDb, SqliteError};

mod v1_import;
pub use v1_import::{V1QuickResumeImportReport, V1StateImportReport};

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    name: "create_userstate_tables",
    sql: "
        CREATE TABLE IF NOT EXISTS watch_progress (
            media_id TEXT PRIMARY KEY NOT NULL,
            position_sec INTEGER NOT NULL,
            duration_sec INTEGER,
            updated_at_epoch_sec INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS audio_preferences (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            device_id TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS favorites (
            media_id TEXT PRIMARY KEY NOT NULL
        );

        CREATE TABLE IF NOT EXISTS recent_items (
            media_id TEXT PRIMARY KEY NOT NULL,
            seen_at_epoch_sec INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_recent_items_seen_at
            ON recent_items (seen_at_epoch_sec DESC);

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY NOT NULL,
            value TEXT NOT NULL
        );
    ",
},
Migration {
    version: 2,
    name: "create_quick_resume_capsules",
    sql: "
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
    ",
}];

/// Thread-safe SQLite-backed implementation of [`UserStatePort`] and persisted user data.
pub struct SqliteUserStateStore {
    db: SqliteDb,
}

impl SqliteUserStateStore {
    /// Opens an in-memory user state store backed by `sqlite-core`.
    pub fn open_in_memory() -> Result<Self, DataError> {
        let db = SqliteDb::open_in_memory().map_err(map_sqlite_err)?;
        Self::init(db)
    }

    /// Opens (or creates) a file-backed user state store backed by `sqlite-core`.
    pub fn open(path: &Path) -> Result<Self, DataError> {
        let db = SqliteDb::open(path).map_err(map_sqlite_err)?;
        Self::init(db)
    }

    fn init(db: SqliteDb) -> Result<Self, DataError> {
        db.run_migrations(MIGRATIONS).map_err(map_sqlite_err)?;
        Ok(Self { db })
    }

    /// Returns `true` if `media_id` is marked as a favorite.
    pub fn is_favorite(&self, media_id: &str) -> Result<bool, DataError> {
        let sql = format!(
            "SELECT EXISTS(SELECT 1 FROM favorites WHERE media_id = {});",
            sql_text(media_id)
        );
        self.db.query_i64(&sql).map(|v| v != 0).map_err(map_sqlite_err)
    }

    /// Lists all favorited media IDs.
    pub fn list_favorites(&self) -> Result<Vec<String>, DataError> {
        let sql = "SELECT COALESCE(json_group_array(media_id), '[]') FROM favorites;";
        let raw = self.db.query_string(sql).map_err(map_sqlite_err)?;
        let mut items: Vec<String> = serde_json::from_str(&raw).map_err(map_json_err)?;
        items.sort();
        Ok(items)
    }

    /// Adds or removes `media_id` from favorites.
    pub fn set_favorite(&self, media_id: &str, is_favorite: bool) -> Result<(), DataError> {
        let id = sql_text(media_id);
        let sql = if is_favorite {
            format!("INSERT OR IGNORE INTO favorites (media_id) VALUES ({id});")
        } else {
            format!("DELETE FROM favorites WHERE media_id = {id};")
        };
        self.exec_tx(&sql)
    }

    /// Lists up to `limit` recently viewed media IDs, newest first.
    pub fn list_recent(&self, limit: usize) -> Result<Vec<String>, DataError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let sql = list_recent_sql(limit);
        let raw = self.db.query_string(&sql).map_err(map_sqlite_err)?;
        serde_json::from_str(&raw).map_err(map_json_err)
    }

    /// Records `media_id` as recently viewed at `seen_at_epoch_sec`.
    pub fn record_recent(&self, media_id: &str, seen_at_epoch_sec: u64) -> Result<(), DataError> {
        let ts = u64_to_i64(seen_at_epoch_sec, "seen_at_epoch_sec")?;
        let sql = format!(
            "INSERT INTO recent_items (media_id, seen_at_epoch_sec) \
             VALUES ({}, {ts}) \
             ON CONFLICT(media_id) DO UPDATE SET seen_at_epoch_sec = excluded.seen_at_epoch_sec;",
            sql_text(media_id)
        );
        self.exec_tx(&sql)
    }

    /// Removes `media_id` from recent items.
    pub fn remove_recent(&self, media_id: &str) -> Result<(), DataError> {
        let sql = format!(
            "DELETE FROM recent_items WHERE media_id = {};",
            sql_text(media_id)
        );
        self.exec_tx(&sql)
    }

    /// Reads a persisted setting by key.
    pub fn get_setting(&self, key: &str) -> Result<Option<String>, DataError> {
        let sql = format!(
            "SELECT COALESCE((SELECT json_quote(value) FROM settings WHERE key = {}), 'null');",
            sql_text(key)
        );
        let raw = self.db.query_string(&sql).map_err(map_sqlite_err)?;
        serde_json::from_str(&raw).map_err(map_json_err)
    }

    /// Creates or updates a persisted setting.
    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), DataError> {
        let sql = format!(
            "INSERT INTO settings (key, value) \
             VALUES ({}, {}) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value;",
            sql_text(key),
            sql_text(value)
        );
        self.exec_tx(&sql)
    }

    /// Deletes a persisted setting if present.
    pub fn delete_setting(&self, key: &str) -> Result<(), DataError> {
        let sql = format!("DELETE FROM settings WHERE key = {};", sql_text(key));
        self.exec_tx(&sql)
    }

    fn exec_tx(&self, sql: &str) -> Result<(), DataError> {
        self.db
            .with_transaction(|tx| tx.execute_batch(sql))
            .map_err(map_sqlite_err)
    }
}

impl UserStatePort for SqliteUserStateStore {
    fn upsert_watch_progress(&self, progress: WatchProgress, _flush: bool) -> Result<(), DataError> {
        let position = u64_to_i64(progress.position_sec, "position_sec")?;
        let duration_sql = match progress.duration_sec {
            Some(duration) => u64_to_i64(duration, "duration_sec")?.to_string(),
            None => "NULL".to_owned(),
        };
        let updated = u64_to_i64(progress.updated_at_epoch_sec, "updated_at_epoch_sec")?;
        let sql = format!(
            "INSERT INTO watch_progress (media_id, position_sec, duration_sec, updated_at_epoch_sec) \
             VALUES ({}, {position}, {duration_sql}, {updated}) \
             ON CONFLICT(media_id) DO UPDATE SET \
                 position_sec = excluded.position_sec, \
                 duration_sec = excluded.duration_sec, \
                 updated_at_epoch_sec = excluded.updated_at_epoch_sec;",
            sql_text(&progress.media_id)
        );
        self.exec_tx(&sql)
    }

    fn get_watch_progress(&self, media_id: &str) -> Result<Option<WatchProgress>, DataError> {
        let sql = format!(
            "SELECT COALESCE(\
                (SELECT json_object(\
                    'media_id', media_id, \
                    'position_sec', position_sec, \
                    'duration_sec', duration_sec, \
                    'updated_at_epoch_sec', updated_at_epoch_sec\
                ) FROM watch_progress WHERE media_id = {}), \
                'null'\
            );",
            sql_text(media_id)
        );
        let raw = self.db.query_string(&sql).map_err(map_sqlite_err)?;
        serde_json::from_str(&raw).map_err(map_json_err)
    }

    fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError> {
        let sql = "SELECT COALESCE((SELECT json_quote(device_id) FROM audio_preferences WHERE id = 1), 'null');";
        let raw = self.db.query_string(sql).map_err(map_sqlite_err)?;
        let device: Option<String> = serde_json::from_str(&raw).map_err(map_json_err)?;
        Ok(device.map(DeviceId))
    }

    fn set_preferred_audio_device(&self, device_id: Option<DeviceId>) -> Result<(), DataError> {
        let sql = match device_id {
            Some(device) => format!(
                "INSERT INTO audio_preferences (id, device_id) \
                 VALUES (1, {}) \
                 ON CONFLICT(id) DO UPDATE SET device_id = excluded.device_id;",
                sql_text(&device.0)
            ),
            None => "DELETE FROM audio_preferences WHERE id = 1;".to_owned(),
        };
        self.exec_tx(&sql)
    }
}

/// Encodes a UTF-8 string as an injection-proof SQLite `CAST(X'...' AS TEXT)` literal.
fn sql_text(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(bytes.len() * 2 + 17);
    out.push_str("CAST(X'");
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out.push_str("' AS TEXT)");
    out
}

fn u64_to_i64(value: u64, field: &str) -> Result<i64, DataError> {
    i64::try_from(value).map_err(|_| DataError::Storage {
        message: format!("{field} exceeds SQLite INTEGER range"),
    })
}

fn map_sqlite_err(err: SqliteError) -> DataError {
    DataError::Storage {
        message: err.to_string(),
    }
}

fn map_json_err(err: serde_json::Error) -> DataError {
    DataError::Storage {
        message: format!("failed to decode sqlite json result: {err}"),
    }
}
fn list_recent_sql(limit: usize) -> String {
    let clamped = limit.min(i64::MAX as usize);
    format!(
        "SELECT COALESCE(json_group_array(media_id), '[]') \
         FROM (SELECT media_id, seen_at_epoch_sec FROM recent_items \
         ORDER BY seen_at_epoch_sec DESC, media_id ASC LIMIT {clamped});"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn list_recent_short_circuits_zero_and_enforces_sql_order_and_limit() {
        let store = SqliteUserStateStore::open_in_memory().expect("open_in_memory");
        store.record_recent("c", 10).expect("record c");
        store.record_recent("b", 20).expect("record b");
        store.record_recent("a", 20).expect("record a");
        store.record_recent("d", 30).expect("record d");

        assert!(store.list_recent(0).expect("limit 0").is_empty());
        assert_eq!(
            store.list_recent(3).expect("limit 3"),
            vec!["d".to_owned(), "a".to_owned(), "b".to_owned()]
        );
        assert_eq!(
            store.list_recent(10).expect("limit 10"),
            vec![
                "d".to_owned(),
                "a".to_owned(),
                "b".to_owned(),
                "c".to_owned()
            ]
        );

        let sql = list_recent_sql(5);
        assert!(sql.contains("ORDER BY seen_at_epoch_sec DESC, media_id ASC"));
        assert!(sql.contains("LIMIT 5"));
    }

    #[test]
    fn list_recent_explain_query_plan_uses_index_and_order_by() {
        let store = SqliteUserStateStore::open_in_memory().expect("open_in_memory");
        let sql = list_recent_sql(5);
        let explain_sql = format!("EXPLAIN QUERY PLAN {sql}");
        // Verify SQLite compiles and produces a query plan row through sqlite-core.
        let plan_root_id = store
            .db
            .query_i64(&explain_sql)
            .expect("EXPLAIN QUERY PLAN should succeed");
        assert!(plan_root_id >= 0);

        // sqlite-core only exposes column 0 from query_row; inspect the detail column (index 3)
        // for the exact schema and query via python3's stdlib sqlite3 module.
        let output = Command::new("python3")
            .args([
                "-c",
                "import sqlite3, sys; c = sqlite3.connect(':memory:'); c.executescript(sys.argv[1]); print(chr(10).join(row[3] for row in c.execute('EXPLAIN QUERY PLAN ' + sys.argv[2]).fetchall()))",
                MIGRATIONS[0].sql,
                &sql,
            ])
            .output()
            .expect("run python3 to inspect EXPLAIN QUERY PLAN detail");
        assert!(
            output.status.success(),
            "python3 failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let plan = String::from_utf8(output.stdout).expect("utf-8 query plan");
        assert!(
            plan.contains("idx_recent_items_seen_at"),
            "expected idx_recent_items_seen_at in query plan, got:\n{plan}"
        );
        assert!(
            plan.contains("ORDER BY") || plan.contains("USING INDEX"),
            "expected ORDER BY or USING INDEX in query plan, got:\n{plan}"
        );
    }
}

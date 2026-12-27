//! Read-only, idempotent importers for V1 `state.db` and `quick_resume.db`.

use std::path::Path;

use contracts::data::DataError;
use sqlite_core::{SqlValue, SqliteDb};

use crate::{map_sqlite_err, SqliteUserStateStore};

/// Summary counts returned by [`SqliteUserStateStore::import_v1_state`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct V1StateImportReport {
    pub resume_imported: usize,
    pub resume_skipped_older: usize,
    pub favorites_imported: usize,
    pub recent_imported: usize,
    pub prefs_imported: usize,
}

/// Summary counts returned by [`SqliteUserStateStore::import_v1_quick_resume`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct V1QuickResumeImportReport {
    pub capsules_imported: usize,
    pub capsules_skipped_older: usize,
}

impl SqliteUserStateStore {
    /// Imports resume progress, favorites, recent apps, and prefs from a V1 `state.db`
    /// opened strictly read-only. Preserves newer V2 watch progress and recent entries.
    pub fn import_v1_state(&self, path: &Path) -> Result<V1StateImportReport, DataError> {
        let src = open_v1_ro(path)?;
        let resume_rows = src.query_rows("SELECT media_key, pos, total, updated_at FROM resume;", &[]).map_err(map_sqlite_err)?;
        let fav_rows = src.query_rows("SELECT fav_key FROM favourites;", &[]).map_err(map_sqlite_err)?;
        let recent_rows = src.query_rows("SELECT app_id, launched_at FROM app_recent;", &[]).map_err(map_sqlite_err)?;
        let pref_rows = src.query_rows("SELECT key, value FROM prefs;", &[]).map_err(map_sqlite_err)?;
        drop(src);

        let resume: Vec<_> = resume_rows.iter().map(|r| {
            let total = col_i64(r, 2)?;
            let dur = if total > 0 { SqlValue::Integer(total) } else { SqlValue::Null };
            Ok((col_text(r, 0)?.to_owned(), col_i64(r, 1)?.max(0), dur, col_epoch_i64(r, 3)?))
        }).collect::<Result<_, DataError>>()?;
        let favs: Vec<_> = fav_rows.iter().map(|r| Ok(col_text(r, 0)?.to_owned())).collect::<Result<_, DataError>>()?;
        let recents: Vec<_> = recent_rows.iter().map(|r| Ok((col_text(r, 0)?.to_owned(), col_epoch_i64(r, 1)?))).collect::<Result<_, DataError>>()?;
        let prefs: Vec<_> = pref_rows.iter().map(|r| Ok((col_text(r, 0)?.to_owned(), col_text(r, 1)?.to_owned()))).collect::<Result<_, DataError>>()?;

        let mut report = V1StateImportReport::default();
        self.db.with_transaction(|tx| {
            for (media_id, pos, dur, updated) in &resume {
                let changed = tx.execute(
                    "INSERT INTO watch_progress (media_id, position_sec, duration_sec, updated_at_epoch_sec) \
                     VALUES (?1, ?2, ?3, ?4) \
                     ON CONFLICT(media_id) DO UPDATE SET position_sec = excluded.position_sec, \
                         duration_sec = excluded.duration_sec, updated_at_epoch_sec = excluded.updated_at_epoch_sec \
                     WHERE excluded.updated_at_epoch_sec > watch_progress.updated_at_epoch_sec;",
                    &[SqlValue::Text(media_id.clone()), SqlValue::Integer(*pos), dur.clone(), SqlValue::Integer(*updated)],
                )?;
                if changed > 0 { report.resume_imported += 1; } else { report.resume_skipped_older += 1; }
            }
            for id in &favs {
                report.favorites_imported += tx.execute("INSERT OR IGNORE INTO favorites (media_id) VALUES (?1);", &[SqlValue::Text(id.clone())])?;
            }
            for (app_id, ts) in &recents {
                report.recent_imported += tx.execute(
                    "INSERT INTO recent_items (media_id, seen_at_epoch_sec) VALUES (?1, ?2) \
                     ON CONFLICT(media_id) DO UPDATE SET seen_at_epoch_sec = excluded.seen_at_epoch_sec \
                     WHERE excluded.seen_at_epoch_sec > recent_items.seen_at_epoch_sec;",
                    &[SqlValue::Text(app_id.clone()), SqlValue::Integer(*ts)],
                )?;
            }
            for (k, v) in &prefs {
                report.prefs_imported += tx.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value;",
                    &[SqlValue::Text(k.clone()), SqlValue::Text(v.clone())],
                )?;
            }
            Ok(())
        }).map_err(map_sqlite_err)?;

        Ok(report)
    }

    /// Imports quick-resume capsules from a V1 `quick_resume.db` opened strictly read-only.
    /// Preserves capsules whose `updated_at_ms` is newer or equal.
    pub fn import_v1_quick_resume(&self, path: &Path) -> Result<V1QuickResumeImportReport, DataError> {
        let src = open_v1_ro(path)?;
        let rows = src.query_rows(
            "SELECT app_id, profile_id, schema_v, payload, thumbnail_webp, size_bytes, updated_at_ms \
             FROM quick_resume_capsules;",
            &[],
        ).map_err(map_sqlite_err)?;
        drop(src);

        let mut report = V1QuickResumeImportReport::default();
        self.db.with_transaction(|tx| {
            for row in rows.iter().filter(|r| r.len() >= 7) {
                let changed = tx.execute(
                    "INSERT INTO quick_resume_capsules \
                     (app_id, profile_id, schema_v, payload, thumbnail_webp, size_bytes, updated_at_ms) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                     ON CONFLICT(app_id, profile_id) DO UPDATE SET schema_v = excluded.schema_v, \
                         payload = excluded.payload, thumbnail_webp = excluded.thumbnail_webp, \
                         size_bytes = excluded.size_bytes, updated_at_ms = excluded.updated_at_ms \
                     WHERE excluded.updated_at_ms > quick_resume_capsules.updated_at_ms;",
                    &row[..7],
                )?;
                if changed > 0 { report.capsules_imported += 1; } else { report.capsules_skipped_older += 1; }
            }
            Ok(())
        }).map_err(map_sqlite_err)?;

        Ok(report)
    }
}

fn open_v1_ro(path: &Path) -> Result<SqliteDb, DataError> {
    if !path.exists() {
        return Err(DataError::NotFound { resource: path.display().to_string() });
    }
    SqliteDb::open_read_only(path).map_err(map_sqlite_err)
}

fn col_text(row: &[SqlValue], idx: usize) -> Result<&str, DataError> {
    match row.get(idx) {
        Some(SqlValue::Text(s)) => Ok(s.as_str()),
        other => Err(DataError::Storage { message: format!("expected TEXT at column {idx}, got {other:?}") }),
    }
}

fn col_i64(row: &[SqlValue], idx: usize) -> Result<i64, DataError> {
    match row.get(idx) {
        Some(SqlValue::Integer(v)) => Ok(*v),
        other => Err(DataError::Storage { message: format!("expected INTEGER at column {idx}, got {other:?}") }),
    }
}

fn col_epoch_i64(row: &[SqlValue], idx: usize) -> Result<i64, DataError> {
    match row.get(idx) {
        Some(SqlValue::Integer(v)) => Ok((*v).max(0)),
        Some(SqlValue::Real(v)) if v.is_finite() => Ok(v.max(0.0) as i64),
        other => Err(DataError::Storage { message: format!("expected numeric timestamp at column {idx}, got {other:?}") }),
    }
}

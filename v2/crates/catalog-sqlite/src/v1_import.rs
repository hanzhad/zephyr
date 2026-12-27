//! Read-only, idempotent importer for V1 `sweettv.db` catalogs and EPG entries.

use std::collections::BTreeSet;
use std::path::Path;

use contracts::data::DataError;
use contracts::provider::{DrmScheme, EpgEntry, MediaItem, MediaKind, ProviderId};
use search::normalize_query;
use sqlite_core::{SqlValue, SqliteDb};

use crate::{col_i64, col_text, map_sqlite_err, next_revision, storage_err, to_sql_i64, SqliteCatalogStore};

const SWEETTV_PROVIDER: &str = "sweettv";
const V1_TTL_SEC: u64 = 3600;

/// Summary counts returned by [`SqliteCatalogStore::import_v1_sweettv`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct V1ImportReport {
    pub channels_imported: usize,
    pub titles_imported: usize,
    pub programmes_imported: usize,
}

impl SqliteCatalogStore {
    /// Imports channels, VOD titles, and EPG programmes from a V1 `sweettv.db` file
    /// opened strictly read-only. Re-running with the same source is idempotent and
    /// never tombstones existing V2 rows or overwrites newer V2 entries.
    pub fn import_v1_sweettv(&self, path: &Path) -> Result<V1ImportReport, DataError> {
        if !path.exists() {
            return Err(DataError::NotFound {
                resource: path.display().to_string(),
            });
        }
        let src = SqliteDb::open_read_only(path).map_err(map_sqlite_err)?;
        let provider = ProviderId(SWEETTV_PROVIDER.to_owned());

        let ch_rows = src
            .query_rows("SELECT cid, name, category_json, updated_at FROM channels ORDER BY cid;", &[])
            .map_err(map_sqlite_err)?;
        let mut catalog_rows: Vec<(&str, MediaItem, String, String, i64)> = Vec::new();
        for r in &ch_rows {
            let item = MediaItem {
                id: col_text(r, 0)?.to_owned(),
                provider: provider.clone(),
                kind: MediaKind::LiveChannel,
                title: col_text(r, 1)?.to_owned(),
                category: first_json_str(col_text(r, 2)?),
                poster_asset: None,
                duration_sec: None,
                drm_scheme: DrmScheme::None,
            };
            let fetched_i64 = to_sql_i64(to_u64(col_i64(r, 3)?), "fetched_at_epoch_sec")?;
            let title_norm = normalize_query(&item.title);
            let json = serde_json::to_string(&item)
                .map_err(|e| storage_err(format!("failed to encode MediaItem: {e}")))?;
            catalog_rows.push(("live", item, title_norm, json, fetched_i64));
        }

        let title_rows = src
            .query_rows(
                "SELECT title_key, kind, title, duration, genres_json, updated_at FROM titles ORDER BY title_key;",
                &[],
            )
            .map_err(map_sqlite_err)?;
        for r in &title_rows {
            let kind = match col_text(r, 1)? {
                "series" => MediaKind::Series,
                "episode" => MediaKind::Episode,
                _ => MediaKind::Movie,
            };
            let dur = col_i64(r, 3)?;
            let item = MediaItem {
                id: col_text(r, 0)?.to_owned(),
                provider: provider.clone(),
                kind,
                title: col_text(r, 2)?.to_owned(),
                category: first_json_str(col_text(r, 4)?),
                poster_asset: None,
                duration_sec: (dur > 0).then_some(dur as u64),
                drm_scheme: DrmScheme::None,
            };
            let fetched_i64 = to_sql_i64(to_u64(col_i64(r, 5)?), "fetched_at_epoch_sec")?;
            let title_norm = normalize_query(&item.title);
            let json = serde_json::to_string(&item)
                .map_err(|e| storage_err(format!("failed to encode MediaItem: {e}")))?;
            catalog_rows.push(("vod", item, title_norm, json, fetched_i64));
        }

        let prog_rows = src
            .query_rows(
                "SELECT cid, title, description, time_start, time_stop, day_key, updated_at \
                 FROM programmes ORDER BY day_key, cid, time_start, time_stop;",
                &[],
            )
            .map_err(map_sqlite_err)?;
        let mut epg_rows: Vec<(String, EpgEntry, i64, i64, String, i64)> =
            Vec::with_capacity(prog_rows.len());
        let mut epg_days: BTreeSet<String> = BTreeSet::new();
        for r in &prog_rows {
            let desc = col_text(r, 2)?;
            let day_key = col_text(r, 5)?.to_owned();
            let start = to_u64(col_i64(r, 3)?);
            let end = to_u64(col_i64(r, 4)?);
            let entry = EpgEntry {
                channel_id: col_text(r, 0)?.to_owned(),
                title: col_text(r, 1)?.to_owned(),
                start_epoch_sec: start,
                end_epoch_sec: end,
                description: (!desc.is_empty()).then(|| desc.to_owned()),
            };
            let start_i64 = to_sql_i64(start, "start_epoch_sec")?;
            let end_i64 = to_sql_i64(end, "end_epoch_sec")?;
            let fetched_i64 = to_sql_i64(to_u64(col_i64(r, 6)?), "fetched_at_epoch_sec")?;
            let json = serde_json::to_string(&entry)
                .map_err(|e| storage_err(format!("failed to encode EpgEntry: {e}")))?;
            epg_days.insert(day_key.clone());
            epg_rows.push((day_key, entry, start_i64, end_i64, json, fetched_i64));
        }
        drop(src);

        let report = V1ImportReport {
            channels_imported: ch_rows.len(),
            titles_imported: title_rows.len(),
            programmes_imported: prog_rows.len(),
        };
        if catalog_rows.is_empty() && epg_rows.is_empty() {
            return Ok(report);
        }

        let mut state = self.lock_state()?;
        let revision = next_revision(state.revision)?;
        let rev_i64 = to_sql_i64(revision, "revision")?;
        let ttl_i64 = to_sql_i64(V1_TTL_SEC, "ttl_sec")?;
        let prov = SqlValue::Text(provider.0.clone());

        self.db
            .with_transaction(|tx| {
                tx.execute(
                    "UPDATE catalog_meta SET revision = ?1 WHERE id = 1;",
                    &[SqlValue::Integer(rev_i64)],
                )?;
                for (scope, item, title_norm, json, fetched_i64) in &catalog_rows {
                    let scope_v = SqlValue::Text((*scope).to_owned());
                    let id_v = SqlValue::Text(item.id.clone());
                    tx.execute(
                        "INSERT INTO catalog_items (provider, scope, item_id, title, title_norm, \
                         payload_json, revision, tombstoned, fetched_at_epoch_sec, ttl_sec, etag) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, NULL) \
                         ON CONFLICT(provider, scope, item_id) DO UPDATE SET \
                         title = excluded.title, title_norm = excluded.title_norm, \
                         payload_json = excluded.payload_json, revision = excluded.revision, \
                         tombstoned = 0, fetched_at_epoch_sec = excluded.fetched_at_epoch_sec, \
                         ttl_sec = excluded.ttl_sec, etag = excluded.etag \
                         WHERE excluded.fetched_at_epoch_sec > catalog_items.fetched_at_epoch_sec;",
                        &[
                            prov.clone(),
                            scope_v.clone(),
                            id_v.clone(),
                            SqlValue::Text(item.title.clone()),
                            SqlValue::Text(title_norm.clone()),
                            SqlValue::Text(json.clone()),
                            SqlValue::Integer(rev_i64),
                            SqlValue::Integer(*fetched_i64),
                            SqlValue::Integer(ttl_i64),
                        ],
                    )?;
                    tx.execute(
                        "DELETE FROM catalog_items_fts WHERE rowid = \
                         (SELECT rowid FROM catalog_items WHERE provider = ?1 AND scope = ?2 AND item_id = ?3);",
                        &[prov.clone(), scope_v.clone(), id_v.clone()],
                    )?;
                    tx.execute(
                        "INSERT INTO catalog_items_fts (rowid, title_norm) \
                         SELECT rowid, title_norm FROM catalog_items \
                         WHERE provider = ?1 AND scope = ?2 AND item_id = ?3 AND tombstoned = 0;",
                        &[prov.clone(), scope_v, id_v],
                    )?;
                }
                for (day_key, entry, start_i64, end_i64, json, fetched_i64) in &epg_rows {
                    tx.execute(
                        "INSERT INTO epg_entries (provider, day_utc, channel_id, start_epoch_sec, \
                         end_epoch_sec, payload_json, revision, tombstoned, fetched_at_epoch_sec, ttl_sec, etag) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, NULL) \
                         ON CONFLICT(provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec) DO NOTHING;",
                        &[
                            prov.clone(),
                            SqlValue::Text(day_key.clone()),
                            SqlValue::Text(entry.channel_id.clone()),
                            SqlValue::Integer(*start_i64),
                            SqlValue::Integer(*end_i64),
                            SqlValue::Text(json.clone()),
                            SqlValue::Integer(rev_i64),
                            SqlValue::Integer(*fetched_i64),
                            SqlValue::Integer(ttl_i64),
                        ],
                    )?;
                }
                Ok(())
            })
            .map_err(map_sqlite_err)?;

        let mut touched_scopes: BTreeSet<&str> = BTreeSet::new();
        for (scope, ..) in &catalog_rows {
            touched_scopes.insert(scope);
        }
        for scope in touched_scopes {
            let rows = self
                .db
                .query_rows(
                    "SELECT item_id FROM catalog_items WHERE provider = ?1 AND scope = ?2 AND tombstoned = 0 ORDER BY item_id;",
                    &[prov.clone(), SqlValue::Text(scope.to_owned())],
                )
                .map_err(map_sqlite_err)?;
            let mut ids = BTreeSet::new();
            for r in &rows {
                ids.insert(col_text(r, 0)?.to_owned());
            }
            state.active_items.insert((provider.0.clone(), scope.to_owned()), ids);
        }
        for day_key in epg_days {
            let rows = self
                .db
                .query_rows(
                    "SELECT channel_id, start_epoch_sec, end_epoch_sec FROM epg_entries \
                     WHERE provider = ?1 AND day_utc = ?2 AND tombstoned = 0 \
                     ORDER BY channel_id, start_epoch_sec, end_epoch_sec;",
                    &[prov.clone(), SqlValue::Text(day_key.clone())],
                )
                .map_err(map_sqlite_err)?;
            let mut keys = BTreeSet::new();
            for r in &rows {
                let start = to_u64(col_i64(r, 1)?);
                let end = to_u64(col_i64(r, 2)?);
                keys.insert((col_text(r, 0)?.to_owned(), start, end));
            }
            state.active_epg.insert((provider.0.clone(), day_key), keys);
        }
        state.revision = revision;

        Ok(report)
    }
}

fn first_json_str(raw: &str) -> Option<String> {
    serde_json::from_str::<Vec<String>>(raw)
        .ok()
        .and_then(|v| v.into_iter().find(|s| !s.is_empty()))
}

fn to_u64(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

//! SQLite-backed persistent catalog and EPG store with FTS5 Unicode search.
//!
//! Built exclusively over [`sqlite_core::SqliteDb`] (Law 3) and [`search::normalize_query`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use catalog::{CatalogReadPort, CatalogSearchPort};
use contracts::data::{BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta};
use contracts::provider::{EpgEntry, MediaItem, ProviderId};
use search::{normalize_query, SearchHit};
use sqlite_core::{Migration, SqlValue, SqliteDb, SqliteError};

mod v1_import;
pub use v1_import::V1ImportReport;

const SCORE_EXACT: u32 = 1_000;
const SCORE_PREFIX: u32 = 800;
const SCORE_FTS5: u32 = 600;
const SCORE_SUBSTRING: u32 = 400;

const MIGRATIONS: &[Migration] = &[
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

type ScopeKey = (String, String);
type EpgKey = (String, u64, u64);

struct StoreState {
    revision: u64,
    active_items: HashMap<ScopeKey, BTreeSet<String>>,
    active_epg: HashMap<ScopeKey, BTreeSet<EpgKey>>,
}

/// Persistent SQLite implementation of [`CatalogIngestPort`], [`CatalogReadPort`],
/// and [`CatalogSearchPort`] backed by FTS5 Unicode search.
pub struct SqliteCatalogStore {
    db: SqliteDb,
    state: Mutex<StoreState>,
}

impl SqliteCatalogStore {
    /// Opens an in-memory SQLite catalog store and applies migrations.
    pub fn open_in_memory() -> Result<Self, DataError> {
        Self::init(SqliteDb::open_in_memory().map_err(map_sqlite_err)?)
    }

    /// Opens (or creates) a file-backed SQLite catalog store, applies migrations,
    /// backfills v1 rows when migrating, and hydrates revision/active-key state.
    pub fn open(path: &Path) -> Result<Self, DataError> {
        Self::init(SqliteDb::open(path).map_err(map_sqlite_err)?)
    }

    /// Searches active catalog items via bounded 3-tier ranking:
    /// exact/prefix `title_norm`, then FTS5 `MATCH`, then `instr` fallback.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let q = normalize_query(query);
        if q.is_empty() {
            return Ok(Vec::new());
        }

        let limit_v = SqlValue::Integer(i64::try_from(limit).unwrap_or(i64::MAX));
        let mut hits = Vec::with_capacity(limit);
        let mut seen = HashSet::new();

        let tier1 = self.db.query_rows(
            "SELECT provider, scope, item_id, title, title_norm FROM catalog_items \
             WHERE tombstoned = 0 AND (title_norm = ?1 OR title_norm LIKE ?2) \
             ORDER BY CASE WHEN title_norm = ?1 THEN 0 ELSE 1 END, item_id, provider, scope LIMIT ?3;",
            &[SqlValue::Text(q.clone()), SqlValue::Text(format!("{q}%")), limit_v.clone()],
        ).map_err(map_sqlite_err)?;
        if push_hits(tier1, limit, &mut seen, &mut hits, |row| {
            Ok(if col_text(row, 4)? == q { SCORE_EXACT } else { SCORE_PREFIX })
        })? {
            return Ok(hits);
        }

        let fts_q = build_fts_query(&q);
        if !fts_q.is_empty() {
            let tier2 = self.db.query_rows(
                "SELECT c.provider, c.scope, c.item_id, c.title FROM catalog_items_fts f \
                 JOIN catalog_items c ON c.rowid = f.rowid \
                 WHERE catalog_items_fts MATCH ?1 AND c.tombstoned = 0 \
                 ORDER BY bm25(catalog_items_fts), c.item_id, c.provider, c.scope LIMIT ?2;",
                &[SqlValue::Text(fts_q), limit_v.clone()],
            ).map_err(map_sqlite_err)?;
            if push_hits(tier2, limit, &mut seen, &mut hits, |_| Ok(SCORE_FTS5))? {
                return Ok(hits);
            }
        }

        let tier3 = self.db.query_rows(
            "SELECT provider, scope, item_id, title FROM catalog_items \
             WHERE tombstoned = 0 AND instr(title_norm, ?1) > 0 \
             ORDER BY item_id, provider, scope LIMIT ?2;",
            &[SqlValue::Text(q), limit_v],
        ).map_err(map_sqlite_err)?;
        let _ = push_hits(tier3, limit, &mut seen, &mut hits, |_| Ok(SCORE_SUBSTRING))?;
        Ok(hits)
    }

    fn init(db: SqliteDb) -> Result<Self, DataError> {
        db.run_migrations(MIGRATIONS).map_err(map_sqlite_err)?;
        backfill_v2_fts(&db)?;
        let rev_raw = db
            .query_i64("SELECT revision FROM catalog_meta WHERE id = 1;")
            .map_err(map_sqlite_err)?;
        let revision = u64::try_from(rev_raw)
            .map_err(|_| storage_err(format!("invalid persisted catalog revision: {rev_raw}")))?;

        let mut active_items: HashMap<ScopeKey, BTreeSet<String>> = HashMap::new();
        for row in db.query_rows(
            "SELECT provider, scope, item_id FROM catalog_items WHERE tombstoned = 0 ORDER BY provider, scope, item_id;",
            &[],
        ).map_err(map_sqlite_err)? {
            active_items
                .entry((col_text(&row, 0)?.to_owned(), col_text(&row, 1)?.to_owned()))
                .or_default()
                .insert(col_text(&row, 2)?.to_owned());
        }

        let mut active_epg: HashMap<ScopeKey, BTreeSet<EpgKey>> = HashMap::new();
        for row in db.query_rows(
            "SELECT provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec \
             FROM epg_entries WHERE tombstoned = 0 \
             ORDER BY provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec;",
            &[],
        ).map_err(map_sqlite_err)? {
            let start = u64::try_from(col_i64(&row, 3)?).map_err(|_| storage_err("negative start"))?;
            let end = u64::try_from(col_i64(&row, 4)?).map_err(|_| storage_err("negative end"))?;
            active_epg
                .entry((col_text(&row, 0)?.to_owned(), col_text(&row, 1)?.to_owned()))
                .or_default()
                .insert((col_text(&row, 2)?.to_owned(), start, end));
        }

        Ok(Self { db, state: Mutex::new(StoreState { revision, active_items, active_epg }) })
    }

    fn lock_state(&self) -> Result<MutexGuard<'_, StoreState>, DataError> {
        self.state.lock().map_err(|_| storage_err("catalog-sqlite state lock poisoned"))
    }
}

impl CatalogIngestPort for SqliteCatalogStore {
    fn commit_catalog_batch(
        &self,
        provider: &ProviderId,
        scope: &str,
        batch: Vec<MediaItem>,
        freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        let dedup: BTreeMap<String, MediaItem> =
            batch.into_iter().map(|i| (i.id.clone(), i)).collect();
        let mut state = self.lock_state()?;
        let revision = next_revision(state.revision)?;
        let (rev_i64, fetched_i64, ttl_i64) = freshness_i64(revision, &freshness)?;
        let etag_val = freshness.etag.clone().map(SqlValue::Text).unwrap_or(SqlValue::Null);
        let encoded: Vec<(&MediaItem, String, String)> = dedup
            .values()
            .map(|item| {
                let json = serde_json::to_string(item)
                    .map_err(|e| storage_err(format!("failed to encode MediaItem: {e}")))?;
                Ok((item, normalize_query(&item.title), json))
            })
            .collect::<Result<_, DataError>>()?;

        self.db.with_transaction(|tx| {
            let (prov, scope_v) = (SqlValue::Text(provider.0.clone()), SqlValue::Text(scope.to_owned()));
            tx.execute("UPDATE catalog_meta SET revision = ?1 WHERE id = 1;", &[SqlValue::Integer(rev_i64)])?;
            tx.execute(
                "DELETE FROM catalog_items_fts WHERE rowid IN (\
                 SELECT rowid FROM catalog_items WHERE provider = ?1 AND scope = ?2 AND tombstoned = 0);",
                &[prov.clone(), scope_v.clone()],
            )?;
            tx.execute(
                "UPDATE catalog_items SET tombstoned = 1, revision = ?3 \
                 WHERE provider = ?1 AND scope = ?2 AND tombstoned = 0;",
                &[prov.clone(), scope_v.clone(), SqlValue::Integer(rev_i64)],
            )?;
            for (item, title_norm, json) in &encoded {
                let id_v = SqlValue::Text(item.id.clone());
                tx.execute(
                    "INSERT INTO catalog_items (provider, scope, item_id, title, title_norm, payload_json, \
                     revision, tombstoned, fetched_at_epoch_sec, ttl_sec, etag) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10) \
                     ON CONFLICT(provider, scope, item_id) DO UPDATE SET title = excluded.title, \
                     title_norm = excluded.title_norm, payload_json = excluded.payload_json, \
                     revision = excluded.revision, tombstoned = 0, \
                     fetched_at_epoch_sec = excluded.fetched_at_epoch_sec, \
                     ttl_sec = excluded.ttl_sec, etag = excluded.etag;",
                    &[
                        prov.clone(), scope_v.clone(), id_v.clone(),
                        SqlValue::Text(item.title.clone()), SqlValue::Text(title_norm.clone()),
                        SqlValue::Text(json.clone()), SqlValue::Integer(rev_i64),
                        SqlValue::Integer(fetched_i64), SqlValue::Integer(ttl_i64), etag_val.clone(),
                    ],
                )?;
                tx.execute(
                    "DELETE FROM catalog_items_fts WHERE rowid = \
                     (SELECT rowid FROM catalog_items WHERE provider = ?1 AND scope = ?2 AND item_id = ?3);",
                    &[prov.clone(), scope_v.clone(), id_v.clone()],
                )?;
                tx.execute(
                    "INSERT INTO catalog_items_fts (rowid, title_norm) \
                     SELECT rowid, title_norm FROM catalog_items WHERE provider = ?1 AND scope = ?2 AND item_id = ?3;",
                    &[prov.clone(), scope_v.clone(), id_v],
                )?;
            }
            Ok(())
        }).map_err(map_sqlite_err)?;

        let scope_key = (provider.0.clone(), scope.to_owned());
        let new_ids: BTreeSet<String> = dedup.keys().cloned().collect();
        let tombstoned_count = state.active_items.get(&scope_key)
            .map(|old| old.iter().filter(|id| !new_ids.contains(*id)).count()).unwrap_or(0);
        let applied_count = new_ids.len();
        state.active_items.insert(scope_key, new_ids);
        state.revision = revision;
        Ok(BatchCommitReceipt { applied_count, tombstoned_count, revision })
    }

    fn commit_epg_batch(
        &self,
        provider: &ProviderId,
        day_utc: &str,
        batch: Vec<EpgEntry>,
        freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        let dedup: BTreeMap<EpgKey, EpgEntry> = batch
            .into_iter()
            .map(|e| ((e.channel_id.clone(), e.start_epoch_sec, e.end_epoch_sec), e))
            .collect();
        let mut state = self.lock_state()?;
        let revision = next_revision(state.revision)?;
        let (rev_i64, fetched_i64, ttl_i64) = freshness_i64(revision, &freshness)?;
        let etag_val = freshness.etag.clone().map(SqlValue::Text).unwrap_or(SqlValue::Null);
        let encoded: Vec<(&EpgEntry, i64, i64, String)> = dedup
            .values()
            .map(|entry| {
                let start_i64 = to_sql_i64(entry.start_epoch_sec, "start_epoch_sec")?;
                let end_i64 = to_sql_i64(entry.end_epoch_sec, "end_epoch_sec")?;
                let json = serde_json::to_string(entry)
                    .map_err(|e| storage_err(format!("failed to encode EpgEntry: {e}")))?;
                Ok((entry, start_i64, end_i64, json))
            })
            .collect::<Result<_, DataError>>()?;

        self.db.with_transaction(|tx| {
            let (prov, day_v) = (SqlValue::Text(provider.0.clone()), SqlValue::Text(day_utc.to_owned()));
            tx.execute("UPDATE catalog_meta SET revision = ?1 WHERE id = 1;", &[SqlValue::Integer(rev_i64)])?;
            tx.execute(
                "UPDATE epg_entries SET tombstoned = 1, revision = ?3 \
                 WHERE provider = ?1 AND day_utc = ?2 AND tombstoned = 0;",
                &[prov.clone(), day_v.clone(), SqlValue::Integer(rev_i64)],
            )?;
            for (entry, start_i64, end_i64, json) in &encoded {
                tx.execute(
                    "INSERT INTO epg_entries (provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec, \
                     payload_json, revision, tombstoned, fetched_at_epoch_sec, ttl_sec, etag) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10) \
                     ON CONFLICT(provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec) DO UPDATE SET \
                     payload_json = excluded.payload_json, revision = excluded.revision, tombstoned = 0, \
                     fetched_at_epoch_sec = excluded.fetched_at_epoch_sec, \
                     ttl_sec = excluded.ttl_sec, etag = excluded.etag;",
                    &[
                        prov.clone(), day_v.clone(), SqlValue::Text(entry.channel_id.clone()),
                        SqlValue::Integer(*start_i64), SqlValue::Integer(*end_i64),
                        SqlValue::Text(json.clone()), SqlValue::Integer(rev_i64),
                        SqlValue::Integer(fetched_i64), SqlValue::Integer(ttl_i64), etag_val.clone(),
                    ],
                )?;
            }
            Ok(())
        }).map_err(map_sqlite_err)?;

        let scope_key = (provider.0.clone(), day_utc.to_owned());
        let new_keys: BTreeSet<EpgKey> = dedup.keys().cloned().collect();
        let tombstoned_count = state.active_epg.get(&scope_key)
            .map(|old| old.iter().filter(|k| !new_keys.contains(*k)).count()).unwrap_or(0);
        let applied_count = new_keys.len();
        state.active_epg.insert(scope_key, new_keys);
        state.revision = revision;
        Ok(BatchCommitReceipt { applied_count, tombstoned_count, revision })
    }
}

impl CatalogReadPort for SqliteCatalogStore {
    fn list_items(&self, provider: &ProviderId, scope: &str) -> Result<Vec<MediaItem>, DataError> {
        let rows = self.db.query_rows(
            "SELECT payload_json FROM catalog_items WHERE provider = ?1 AND scope = ?2 AND tombstoned = 0 ORDER BY item_id;",
            &[SqlValue::Text(provider.0.clone()), SqlValue::Text(scope.to_owned())],
        ).map_err(map_sqlite_err)?;
        rows.iter().map(|r| decode_item(col_text(r, 0)?)).collect()
    }

    fn get_item(&self, provider: &ProviderId, scope: &str, item_id: &str) -> Result<Option<MediaItem>, DataError> {
        let rows = self.db.query_rows(
            "SELECT payload_json FROM catalog_items WHERE provider = ?1 AND scope = ?2 AND item_id = ?3 AND tombstoned = 0 LIMIT 1;",
            &[SqlValue::Text(provider.0.clone()), SqlValue::Text(scope.to_owned()), SqlValue::Text(item_id.to_owned())],
        ).map_err(map_sqlite_err)?;
        rows.first().map(|r| decode_item(col_text(r, 0)?)).transpose()
    }

    fn find_item_by_id(&self, item_id: &str) -> Result<Option<MediaItem>, DataError> {
        let rows = self.db.query_rows(
            "SELECT payload_json FROM catalog_items WHERE item_id = ?1 AND tombstoned = 0 ORDER BY provider, scope LIMIT 1;",
            &[SqlValue::Text(item_id.to_owned())],
        ).map_err(map_sqlite_err)?;
        rows.first().map(|r| decode_item(col_text(r, 0)?)).transpose()
    }

    fn list_epg(&self, provider: &ProviderId, channel_id: &str, day_utc: &str) -> Result<Vec<EpgEntry>, DataError> {
        let rows = self.db.query_rows(
            "SELECT payload_json FROM epg_entries WHERE provider = ?1 AND day_utc = ?2 AND channel_id = ?3 AND tombstoned = 0 ORDER BY start_epoch_sec, end_epoch_sec;",
            &[SqlValue::Text(provider.0.clone()), SqlValue::Text(day_utc.to_owned()), SqlValue::Text(channel_id.to_owned())],
        ).map_err(map_sqlite_err)?;
        rows.iter()
            .map(|r| serde_json::from_str(col_text(r, 0)?).map_err(|e| storage_err(format!("decode EpgEntry: {e}"))))
            .collect()
    }
}

impl CatalogSearchPort for SqliteCatalogStore {
    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
        SqliteCatalogStore::search(self, query, limit)
    }
}

fn push_hits(
    rows: Vec<Vec<SqlValue>>,
    limit: usize,
    seen: &mut HashSet<(String, String, String)>,
    hits: &mut Vec<SearchHit>,
    score_fn: impl Fn(&[SqlValue]) -> Result<u32, DataError>,
) -> Result<bool, DataError> {
    for row in rows {
        let key = (col_text(&row, 0)?.to_owned(), col_text(&row, 1)?.to_owned(), col_text(&row, 2)?.to_owned());
        if seen.insert(key.clone()) {
            hits.push(SearchHit { id: key.2, title: col_text(&row, 3)?.to_owned(), score: score_fn(&row)? });
            if hits.len() >= limit {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn backfill_v2_fts(db: &SqliteDb) -> Result<(), DataError> {
    let rows = db.query_rows(
        "SELECT rowid, title, tombstoned FROM catalog_items \
         WHERE (title_norm = '' AND title != '') \
            OR (tombstoned = 0 AND rowid NOT IN (SELECT rowid FROM catalog_items_fts));",
        &[],
    ).map_err(map_sqlite_err)?;
    if rows.is_empty() {
        return Ok(());
    }
    let updates: Vec<(i64, String, i64)> = rows
        .iter()
        .map(|r| Ok((col_i64(r, 0)?, normalize_query(col_text(r, 1)?), col_i64(r, 2)?)))
        .collect::<Result<_, DataError>>()?;
    db.with_transaction(|tx| {
        for (rowid, title_norm, tombstoned) in &updates {
            tx.execute("UPDATE catalog_items SET title_norm = ?1 WHERE rowid = ?2;", &[SqlValue::Text(title_norm.clone()), SqlValue::Integer(*rowid)])?;
            tx.execute("DELETE FROM catalog_items_fts WHERE rowid = ?1;", &[SqlValue::Integer(*rowid)])?;
            if *tombstoned == 0 {
                tx.execute("INSERT INTO catalog_items_fts (rowid, title_norm) VALUES (?1, ?2);", &[SqlValue::Integer(*rowid), SqlValue::Text(title_norm.clone())])?;
            }
        }
        Ok(())
    }).map_err(map_sqlite_err)
}

fn build_fts_query(norm_query: &str) -> String {
    norm_query.split_whitespace().map(|t| format!("\"{}\"*", t.replace('"', ""))).collect::<Vec<_>>().join(" ")
}

fn decode_item(raw: &str) -> Result<MediaItem, DataError> {
    serde_json::from_str(raw).map_err(|e| storage_err(format!("decode MediaItem: {e}")))
}

fn col_text(row: &[SqlValue], idx: usize) -> Result<&str, DataError> {
    match row.get(idx) {
        Some(SqlValue::Text(s)) => Ok(s.as_str()),
        other => Err(storage_err(format!("expected TEXT at column {idx}, got {other:?}"))),
    }
}

fn col_i64(row: &[SqlValue], idx: usize) -> Result<i64, DataError> {
    match row.get(idx) {
        Some(SqlValue::Integer(v)) => Ok(*v),
        other => Err(storage_err(format!("expected INTEGER at column {idx}, got {other:?}"))),
    }
}

fn freshness_i64(revision: u64, f: &FreshnessMeta) -> Result<(i64, i64, i64), DataError> {
    Ok((to_sql_i64(revision, "revision")?, to_sql_i64(f.fetched_at_epoch_sec, "fetched_at_epoch_sec")?, to_sql_i64(f.ttl_sec, "ttl_sec")?))
}

fn next_revision(current: u64) -> Result<u64, DataError> {
    current.checked_add(1).ok_or_else(|| storage_err("catalog revision overflow"))
}

fn to_sql_i64(value: u64, field: &str) -> Result<i64, DataError> {
    i64::try_from(value).map_err(|_| storage_err(format!("{field} overflows SQLite INTEGER")))
}

fn map_sqlite_err(err: SqliteError) -> DataError {
    storage_err(err.to_string())
}

fn storage_err(message: impl Into<String>) -> DataError {
    DataError::Storage { message: message.into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::provider::{DrmScheme, MediaKind};

    fn composite_key(provider: &str, scope: &str, item_id: &str) -> String {
        format!("{}:{}:{}:{provider}{scope}{item_id}", provider.len(), scope.len(), item_id.len())
    }

    fn decode_composite_key(key: &str) -> Option<(&str, &str, &str)> {
        let (p_len, rest) = key.split_once(':')?;
        let (s_len, rest) = rest.split_once(':')?;
        let (i_len, payload) = rest.split_once(':')?;
        let (p_len, s_len, i_len): (usize, usize, usize) =
            (p_len.parse().ok()?, s_len.parse().ok()?, i_len.parse().ok()?);
        let ps_len = p_len.checked_add(s_len)?;
        let total_len = ps_len.checked_add(i_len)?;
        if payload.len() != total_len {
            return None;
        }
        Some((payload.get(..p_len)?, payload.get(p_len..ps_len)?, payload.get(ps_len..total_len)?))
    }

    fn make_item(provider: &ProviderId, id: &str, title: &str) -> MediaItem {
        MediaItem {
            id: id.to_owned(),
            provider: provider.clone(),
            kind: MediaKind::LiveChannel,
            title: title.to_owned(),
            category: None,
            poster_asset: None,
            duration_sec: None,
            drm_scheme: DrmScheme::None,
        }
    }

    fn make_freshness() -> FreshnessMeta {
        FreshnessMeta { fetched_at_epoch_sec: 1_700_000_000, ttl_sec: 300, etag: None }
    }

    #[test]
    fn composite_key_handles_unit_separator_without_truncation_or_collision() {
        let store = SqliteCatalogStore::open_in_memory().expect("open_in_memory");
        let item_with_sep = "a\x1fb";
        let p1 = ProviderId("a".to_owned());
        let p2 = ProviderId("a\x1fb".to_owned());

        store
            .commit_catalog_batch(
                &p1,
                "b\x1fc",
                vec![
                    make_item(&p1, "d", "Collision Alpha"),
                    make_item(&p1, item_with_sep, "Unique Delimited Marker"),
                ],
                make_freshness(),
            )
            .expect("commit tuple 1");
        store
            .commit_catalog_batch(
                &p2,
                "c",
                vec![make_item(&p2, "d", "Collision Beta")],
                make_freshness(),
            )
            .expect("commit tuple 2");

        let hits = store.search("Unique Delimited Marker", 10).expect("search marker");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, item_with_sep);

        let both_before = store.search("Collision", 10).expect("search both before tombstone");
        assert_eq!(both_before.len(), 2);

        store
            .commit_catalog_batch(&p1, "b\x1fc", Vec::new(), make_freshness())
            .expect("tombstone tuple 1");

        let remaining = store.search("Collision", 10).expect("search after tombstone");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "d");
        assert_eq!(remaining[0].title, "Collision Beta");

        let k1 = composite_key("a", "b\x1fc", "d");
        let k2 = composite_key("a\x1fb", "c", "d");
        assert_ne!(k1, k2);
        assert_eq!(decode_composite_key(&k1), Some(("a", "b\x1fc", "d")));
        assert_eq!(decode_composite_key(&k2), Some(("a\x1fb", "c", "d")));
    }
}

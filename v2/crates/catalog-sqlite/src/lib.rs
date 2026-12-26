//! SQLite-backed persistent catalog and EPG store with FTS5 Unicode search.
//!
//! Built exclusively over [`sqlite_core::SqliteDb`] (Law 3) and [`search::normalize_query`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use catalog::{CatalogReadPort, CatalogSearchPort};
use contracts::data::{BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta};
use contracts::provider::{EpgEntry, MediaItem, ProviderId};
use search::{normalize_query, SearchHit};
use sqlite_core::{Migration, SqlValue, SqliteDb, SqliteError};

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
        name: "catalog_sqlite_fts5_v2",
        sql: "
            CREATE INDEX IF NOT EXISTS idx_catalog_items_item_id
                ON catalog_items (item_id, tombstoned);
            ALTER TABLE catalog_items ADD COLUMN title_norm TEXT NOT NULL DEFAULT '';
            CREATE VIRTUAL TABLE IF NOT EXISTS catalog_items_fts USING fts5(
                title,
                provider UNINDEXED,
                scope UNINDEXED,
                item_id UNINDEXED,
                tokenize='unicode61 remove_diacritics 0',
                prefix='2 3'
            );
            INSERT INTO catalog_items_fts (rowid, title, provider, scope, item_id)
            SELECT rowid, title, provider, scope, item_id
            FROM catalog_items
            WHERE tombstoned = 0;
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
/// and [`CatalogSearchPort`] backed by FTS5 (`unicode61 remove_diacritics 0`, `prefix='2 3'`).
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
    /// and hydrates revision and active-key counters without `group_concat`.
    pub fn open(path: &Path) -> Result<Self, DataError> {
        Self::init(SqliteDb::open(path).map_err(map_sqlite_err)?)
    }

    /// Searches active catalog items by Unicode/Cyrillic/Ukrainian FTS5 match.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
        <Self as CatalogSearchPort>::search(self, query, limit)
    }

    fn init(db: SqliteDb) -> Result<Self, DataError> {
        db.run_migrations(MIGRATIONS).map_err(map_sqlite_err)?;
        let rev_raw = db
            .query_i64("SELECT revision FROM catalog_meta WHERE id = 1;")
            .map_err(map_sqlite_err)?;
        let revision = u64::try_from(rev_raw)
            .map_err(|_| storage_err(format!("invalid persisted catalog revision: {rev_raw}")))?;

        let missing_norm = db
            .query_rows(
                "SELECT rowid, title FROM catalog_items WHERE tombstoned = 0 AND title_norm = '' AND title != '';",
                &[],
            )
            .map_err(map_sqlite_err)?;
        if !missing_norm.is_empty() {
            db.with_transaction(|tx| {
                for row in &missing_norm {
                    if let (Some(SqlValue::Integer(rowid)), Some(SqlValue::Text(title))) =
                        (row.first(), row.get(1))
                    {
                        tx.execute(
                            "UPDATE catalog_items SET title_norm = ?1 WHERE rowid = ?2;",
                            &[SqlValue::Text(normalize_query(title)), SqlValue::Integer(*rowid)],
                        )?;
                    }
                }
                Ok(())
            })
            .map_err(map_sqlite_err)?;
        }

        let mut active_items: HashMap<ScopeKey, BTreeSet<String>> = HashMap::new();
        db.query_each(
            "SELECT provider, scope, item_id FROM catalog_items \
             WHERE tombstoned = 0 ORDER BY provider, scope, item_id;",
            &[],
            |row| {
                if let (
                    Some(SqlValue::Text(provider)),
                    Some(SqlValue::Text(scope)),
                    Some(SqlValue::Text(item_id)),
                ) = (row.first(), row.get(1), row.get(2))
                {
                    active_items
                        .entry((provider.clone(), scope.clone()))
                        .or_default()
                        .insert(item_id.clone());
                }
                Ok(())
            },
        )
        .map_err(map_sqlite_err)?;

        let mut active_epg: HashMap<ScopeKey, BTreeSet<EpgKey>> = HashMap::new();
        db.query_each(
            "SELECT provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec \
             FROM epg_entries WHERE tombstoned = 0 \
             ORDER BY provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec;",
            &[],
            |row| {
                if let (
                    Some(SqlValue::Text(provider)),
                    Some(SqlValue::Text(day_utc)),
                    Some(SqlValue::Text(channel_id)),
                    Some(SqlValue::Integer(start)),
                    Some(SqlValue::Integer(end)),
                ) = (row.first(), row.get(1), row.get(2), row.get(3), row.get(4))
                {
                    if let (Ok(start_u64), Ok(end_u64)) =
                        (u64::try_from(*start), u64::try_from(*end))
                    {
                        active_epg
                            .entry((provider.clone(), day_utc.clone()))
                            .or_default()
                            .insert((channel_id.clone(), start_u64, end_u64));
                    }
                }
                Ok(())
            },
        )
        .map_err(map_sqlite_err)?;

        Ok(Self {
            db,
            state: Mutex::new(StoreState {
                revision,
                active_items,
                active_epg,
            }),
        })
    }

    fn lock_state(&self) -> Result<MutexGuard<'_, StoreState>, DataError> {
        self.state
            .lock()
            .map_err(|_| storage_err("catalog-sqlite state lock poisoned"))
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
        let encoded_items: Vec<(&MediaItem, String)> = dedup
            .values()
            .map(|item| {
                let json = serde_json::to_string(item)
                    .map_err(|e| storage_err(format!("failed to encode MediaItem: {e}")))?;
                Ok((item, json))
            })
            .collect::<Result<Vec<_>, DataError>>()?;

        let mut state = self.lock_state()?;
        let revision = next_revision(state.revision)?;
        let (rev_i64, fetched_i64, ttl_i64) = (
            to_sql_i64(revision, "revision")?,
            to_sql_i64(freshness.fetched_at_epoch_sec, "fetched_at_epoch_sec")?,
            to_sql_i64(freshness.ttl_sec, "ttl_sec")?,
        );
        let provider_val = SqlValue::Text(provider.0.clone());
        let scope_val = SqlValue::Text(scope.to_owned());
        let etag_val = opt_text_value(freshness.etag.as_deref());

        self.db
            .with_transaction(|tx| {
                tx.execute(
                    "UPDATE catalog_meta SET revision = ?1 WHERE id = 1;",
                    &[SqlValue::Integer(rev_i64)],
                )?;
                tx.execute(
                    "DELETE FROM catalog_items_fts WHERE rowid IN ( \
                        SELECT rowid FROM catalog_items WHERE provider = ?1 AND scope = ?2);",
                    &[provider_val.clone(), scope_val.clone()],
                )?;
                tx.execute(
                    "UPDATE catalog_items SET tombstoned = 1, revision = ?1 \
                     WHERE provider = ?2 AND scope = ?3 AND tombstoned = 0;",
                    &[
                        SqlValue::Integer(rev_i64),
                        provider_val.clone(),
                        scope_val.clone(),
                    ],
                )?;
                for (item, json) in &encoded_items {
                    tx.execute(
                        "INSERT INTO catalog_items (provider, scope, item_id, title, title_norm, payload_json, revision, tombstoned, fetched_at_epoch_sec, ttl_sec, etag) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10) \
                         ON CONFLICT(provider, scope, item_id) DO UPDATE SET \
                         title = excluded.title, title_norm = excluded.title_norm, payload_json = excluded.payload_json, revision = excluded.revision, \
                         tombstoned = 0, fetched_at_epoch_sec = excluded.fetched_at_epoch_sec, ttl_sec = excluded.ttl_sec, etag = excluded.etag;",
                        &[
                            provider_val.clone(),
                            scope_val.clone(),
                            SqlValue::Text(item.id.clone()),
                            SqlValue::Text(item.title.clone()),
                            SqlValue::Text(normalize_query(&item.title)),
                            SqlValue::Text(json.clone()),
                            SqlValue::Integer(rev_i64),
                            SqlValue::Integer(fetched_i64),
                            SqlValue::Integer(ttl_i64),
                            etag_val.clone(),
                        ],
                    )?;
                }
                tx.execute(
                    "INSERT INTO catalog_items_fts (rowid, title, provider, scope, item_id) \
                     SELECT rowid, title, provider, scope, item_id \
                     FROM catalog_items WHERE provider = ?1 AND scope = ?2 AND tombstoned = 0;",
                    &[provider_val.clone(), scope_val.clone()],
                )?;
                Ok(())
            })
            .map_err(map_sqlite_err)?;

        let scope_key = (provider.0.clone(), scope.to_owned());
        let new_ids: BTreeSet<String> = dedup.keys().cloned().collect();
        let tombstoned_count = state
            .active_items
            .get(&scope_key)
            .map(|old| old.iter().filter(|id| !new_ids.contains(*id)).count())
            .unwrap_or(0);
        let applied_count = new_ids.len();
        state.active_items.insert(scope_key, new_ids);
        state.revision = revision;
        Ok(BatchCommitReceipt {
            applied_count,
            tombstoned_count,
            revision,
        })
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
        let encoded_entries: Vec<(&EpgEntry, i64, i64, String)> = dedup
            .values()
            .map(|entry| {
                let start_i64 = to_sql_i64(entry.start_epoch_sec, "start_epoch_sec")?;
                let end_i64 = to_sql_i64(entry.end_epoch_sec, "end_epoch_sec")?;
                let json = serde_json::to_string(entry)
                    .map_err(|e| storage_err(format!("failed to encode EpgEntry: {e}")))?;
                Ok((entry, start_i64, end_i64, json))
            })
            .collect::<Result<Vec<_>, DataError>>()?;

        let mut state = self.lock_state()?;
        let revision = next_revision(state.revision)?;
        let (rev_i64, fetched_i64, ttl_i64) = (
            to_sql_i64(revision, "revision")?,
            to_sql_i64(freshness.fetched_at_epoch_sec, "fetched_at_epoch_sec")?,
            to_sql_i64(freshness.ttl_sec, "ttl_sec")?,
        );
        let provider_val = SqlValue::Text(provider.0.clone());
        let day_val = SqlValue::Text(day_utc.to_owned());
        let etag_val = opt_text_value(freshness.etag.as_deref());

        self.db
            .with_transaction(|tx| {
                tx.execute(
                    "UPDATE catalog_meta SET revision = ?1 WHERE id = 1;",
                    &[SqlValue::Integer(rev_i64)],
                )?;
                tx.execute(
                    "UPDATE epg_entries SET tombstoned = 1, revision = ?1 \
                     WHERE provider = ?2 AND day_utc = ?3 AND tombstoned = 0;",
                    &[
                        SqlValue::Integer(rev_i64),
                        provider_val.clone(),
                        day_val.clone(),
                    ],
                )?;
                for (entry, start_i64, end_i64, json) in &encoded_entries {
                    tx.execute(
                        "INSERT INTO epg_entries (provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec, payload_json, revision, tombstoned, fetched_at_epoch_sec, ttl_sec, etag) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10) \
                         ON CONFLICT(provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec) DO UPDATE SET \
                         payload_json = excluded.payload_json, revision = excluded.revision, tombstoned = 0, \
                         fetched_at_epoch_sec = excluded.fetched_at_epoch_sec, ttl_sec = excluded.ttl_sec, etag = excluded.etag;",
                        &[
                            provider_val.clone(),
                            day_val.clone(),
                            SqlValue::Text(entry.channel_id.clone()),
                            SqlValue::Integer(*start_i64),
                            SqlValue::Integer(*end_i64),
                            SqlValue::Text(json.clone()),
                            SqlValue::Integer(rev_i64),
                            SqlValue::Integer(fetched_i64),
                            SqlValue::Integer(ttl_i64),
                            etag_val.clone(),
                        ],
                    )?;
                }
                Ok(())
            })
            .map_err(map_sqlite_err)?;

        let scope_key = (provider.0.clone(), day_utc.to_owned());
        let new_keys: BTreeSet<EpgKey> = dedup.keys().cloned().collect();
        let tombstoned_count = state
            .active_epg
            .get(&scope_key)
            .map(|old| old.iter().filter(|k| !new_keys.contains(*k)).count())
            .unwrap_or(0);
        let applied_count = new_keys.len();
        state.active_epg.insert(scope_key, new_keys);
        state.revision = revision;
        Ok(BatchCommitReceipt {
            applied_count,
            tombstoned_count,
            revision,
        })
    }
}

impl CatalogReadPort for SqliteCatalogStore {
    fn list_items(&self, provider: &ProviderId, scope: &str) -> Result<Vec<MediaItem>, DataError> {
        let rows = self
            .db
            .query_rows(
                "SELECT payload_json FROM catalog_items \
                 WHERE provider = ?1 AND scope = ?2 AND tombstoned = 0 ORDER BY item_id;",
                &[
                    SqlValue::Text(provider.0.clone()),
                    SqlValue::Text(scope.to_owned()),
                ],
            )
            .map_err(map_sqlite_err)?;
        decode_json_rows(rows, "MediaItem", |s| serde_json::from_str(s))
    }

    fn get_item(
        &self,
        provider: &ProviderId,
        scope: &str,
        item_id: &str,
    ) -> Result<Option<MediaItem>, DataError> {
        let rows = self
            .db
            .query_rows(
                "SELECT payload_json FROM catalog_items \
                 WHERE provider = ?1 AND scope = ?2 AND item_id = ?3 AND tombstoned = 0 LIMIT 1;",
                &[
                    SqlValue::Text(provider.0.clone()),
                    SqlValue::Text(scope.to_owned()),
                    SqlValue::Text(item_id.to_owned()),
                ],
            )
            .map_err(map_sqlite_err)?;
        Ok(decode_json_rows(rows, "MediaItem", |s| serde_json::from_str(s))?.into_iter().next())
    }

    fn find_item_by_id(&self, item_id: &str) -> Result<Option<MediaItem>, DataError> {
        let rows = self
            .db
            .query_rows(
                "SELECT payload_json FROM catalog_items \
                 WHERE item_id = ?1 AND tombstoned = 0 ORDER BY provider, scope LIMIT 1;",
                &[SqlValue::Text(item_id.to_owned())],
            )
            .map_err(map_sqlite_err)?;
        Ok(decode_json_rows(rows, "MediaItem", |s| serde_json::from_str(s))?.into_iter().next())
    }

    fn list_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError> {
        let rows = self
            .db
            .query_rows(
                "SELECT payload_json FROM epg_entries \
                 WHERE provider = ?1 AND day_utc = ?2 AND channel_id = ?3 AND tombstoned = 0 \
                 ORDER BY start_epoch_sec, end_epoch_sec;",
                &[
                    SqlValue::Text(provider.0.clone()),
                    SqlValue::Text(day_utc.to_owned()),
                    SqlValue::Text(channel_id.to_owned()),
                ],
            )
            .map_err(map_sqlite_err)?;
        decode_json_rows(rows, "EpgEntry", |s| serde_json::from_str(s))
    }
}

const SCORE_EXACT: u32 = 1_000;
const SCORE_PREFIX: u32 = 800;
const SCORE_WORD_PREFIX: u32 = 600;
const SCORE_SUBSTRING: u32 = 400;

impl CatalogSearchPort for SqliteCatalogStore {
    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let norm_query = normalize_query(query);
        if norm_query.is_empty() {
            return Ok(Vec::new());
        }
        let candidate_limit = limit.saturating_mul(4).max(64);
        let candidate_limit_i64 = i64::try_from(candidate_limit).unwrap_or(i64::MAX);
        let match_expr = build_fts5_match_query(&norm_query);

        let mut hits_by_key: HashMap<(String, String, String), SearchHit> = HashMap::new();
        let fts_rows = self
            .db
            .query_rows(
                "SELECT provider, scope, item_id, title \
                 FROM catalog_items_fts \
                 WHERE catalog_items_fts MATCH ?1 \
                 ORDER BY bm25(catalog_items_fts), item_id \
                 LIMIT ?2;",
                &[
                    SqlValue::Text(match_expr),
                    SqlValue::Integer(candidate_limit_i64),
                ],
            )
            .map_err(map_sqlite_err)?;
        collect_scored_hits(&mut hits_by_key, fts_rows, &norm_query, "FTS5 search")?;

        if hits_by_key.len() < limit {
            let fallback_rows = self
                .db
                .query_rows(
                    "SELECT provider, scope, item_id, title \
                     FROM catalog_items \
                     WHERE tombstoned = 0 AND instr(title_norm, ?1) > 0 \
                     ORDER BY item_id \
                     LIMIT ?2;",
                    &[
                        SqlValue::Text(norm_query.clone()),
                        SqlValue::Integer(candidate_limit_i64),
                    ],
                )
                .map_err(map_sqlite_err)?;
            collect_scored_hits(
                &mut hits_by_key,
                fallback_rows,
                &norm_query,
                "fallback search",
            )?;
        }

        let mut hits: Vec<SearchHit> = hits_by_key.into_values().collect();
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
        hits.truncate(limit);
        Ok(hits)
    }
}

fn collect_scored_hits(
    hits_by_key: &mut HashMap<(String, String, String), SearchHit>,
    rows: Vec<Vec<SqlValue>>,
    norm_query: &str,
    label: &str,
) -> Result<(), DataError> {
    for row in rows {
        let (
            Some(SqlValue::Text(provider)),
            Some(SqlValue::Text(scope)),
            Some(SqlValue::Text(id)),
            Some(SqlValue::Text(title)),
        ) = (row.first(), row.get(1), row.get(2), row.get(3))
        else {
            return Err(storage_err(format!("corrupt {label} result row")));
        };
        let norm_title = normalize_query(title);
        if let Some(score) = score_match(&norm_title, norm_query) {
            let key = (provider.clone(), scope.clone(), id.clone());
            let replace = hits_by_key
                .get(&key)
                .map(|existing| score > existing.score)
                .unwrap_or(true);
            if replace {
                hits_by_key.insert(
                    key,
                    SearchHit {
                        id: id.clone(),
                        title: title.clone(),
                        score,
                    },
                );
            }
        }
    }
    Ok(())
}

fn build_fts5_match_query(norm_query: &str) -> String {
    norm_query
        .split(' ')
        .filter(|tok| !tok.is_empty())
        .map(|tok| format!("\"{tok}\"*"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn score_match(norm_title: &str, norm_query: &str) -> Option<u32> {
    if norm_title == norm_query {
        Some(SCORE_EXACT)
    } else if norm_title.starts_with(norm_query) {
        Some(SCORE_PREFIX)
    } else if has_word_prefix(norm_title, norm_query) {
        Some(SCORE_WORD_PREFIX)
    } else if norm_title.contains(norm_query) {
        Some(SCORE_SUBSTRING)
    } else {
        None
    }
}

fn has_word_prefix(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(' ') {
        let word_start = start + rel + 1;
        if haystack[word_start..].starts_with(needle) {
            return true;
        }
        start = word_start;
    }
    false
}

fn decode_json_rows<T>(
    rows: Vec<Vec<SqlValue>>,
    label: &str,
    decode: impl Fn(&str) -> serde_json::Result<T>,
) -> Result<Vec<T>, DataError> {
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(SqlValue::Text(json)) = row.first() else {
            return Err(storage_err(format!("corrupt {label} payload row")));
        };
        let value = decode(json).map_err(|e| storage_err(format!("decode {label}: {e}")))?;
        out.push(value);
    }
    Ok(out)
}

fn next_revision(current: u64) -> Result<u64, DataError> {
    current
        .checked_add(1)
        .ok_or_else(|| storage_err("catalog revision overflow"))
}

fn to_sql_i64(value: u64, field: &str) -> Result<i64, DataError> {
    i64::try_from(value).map_err(|_| storage_err(format!("{field} overflows SQLite INTEGER")))
}

fn opt_text_value(value: Option<&str>) -> SqlValue {
    value
        .map(|s| SqlValue::Text(s.to_owned()))
        .unwrap_or(SqlValue::Null)
}

fn map_sqlite_err(err: SqliteError) -> DataError {
    storage_err(err.to_string())
}

fn storage_err(message: impl Into<String>) -> DataError {
    DataError::Storage {
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::provider::{DrmScheme, MediaKind};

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
        FreshnessMeta {
            fetched_at_epoch_sec: 1_700_000_000,
            ttl_sec: 300,
            etag: None,
        }
    }

    #[test]
    fn unit_separator_ids_and_scopes_round_trip_and_tombstone_independently() {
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

        let hits = store
            .search("Unique Delimited Marker", 10)
            .expect("search marker");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, item_with_sep);

        let both_before = store
            .search("Collision", 10)
            .expect("search both before tombstone");
        assert_eq!(both_before.len(), 2);

        store
            .commit_catalog_batch(&p1, "b\x1fc", Vec::new(), make_freshness())
            .expect("tombstone tuple 1");

        let remaining = store
            .search("Collision", 10)
            .expect("search after tombstone");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "d");
        assert_eq!(remaining[0].title, "Collision Beta");
    }
}

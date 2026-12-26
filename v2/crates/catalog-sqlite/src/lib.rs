//! SQLite-backed persistent catalog and EPG store with Unicode search index.
//!
//! Built exclusively over [`sqlite_core::SqliteDb`] (Law 3) and [`search::MemSearchIndex`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use catalog::{CatalogReadPort, CatalogSearchPort};
use contracts::data::{BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta};
use contracts::provider::{EpgEntry, MediaItem, ProviderId};
use search::{MemSearchIndex, SearchHit};
use sqlite_core::{Migration, SqliteDb, SqliteError};

const MIGRATIONS: &[Migration] = &[Migration {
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
}];

type ScopeKey = (String, String);
type EpgKey = (String, u64, u64);

struct StoreState {
    revision: u64,
    search_index: MemSearchIndex,
    active_items: HashMap<ScopeKey, BTreeSet<String>>,
    active_epg: HashMap<ScopeKey, BTreeSet<EpgKey>>,
}

/// Persistent SQLite implementation of [`CatalogIngestPort`] and [`CatalogReadPort`]
/// with an in-memory normalized Unicode/Cyrillic/Ukrainian search index.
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
    /// and hydrates revision counters and search state from existing active rows.
    pub fn open(path: &Path) -> Result<Self, DataError> {
        Self::init(SqliteDb::open(path).map_err(map_sqlite_err)?)
    }

    /// Searches active catalog items by normalized Unicode/Cyrillic/Ukrainian title match.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let state = self.lock_state()?;
        Ok(state
            .search_index
            .search(query, limit)
            .into_iter()
            .map(|mut hit| {
                if let Some((_, _, item_id)) = decode_composite_key(&hit.id) {
                    hit.id = item_id.to_owned();
                }
                hit
            })
            .collect())
    }

    fn init(db: SqliteDb) -> Result<Self, DataError> {
        db.run_migrations(MIGRATIONS).map_err(map_sqlite_err)?;
        let rev_raw = db
            .query_i64("SELECT revision FROM catalog_meta WHERE id = 1;")
            .map_err(map_sqlite_err)?;
        let revision = u64::try_from(rev_raw)
            .map_err(|_| storage_err(format!("invalid persisted catalog revision: {rev_raw}")))?;

        let mut search_index = MemSearchIndex::new();
        let mut active_items: HashMap<ScopeKey, BTreeSet<String>> = HashMap::new();
        for row in query_hex_rows(
            &db,
            "SELECT COALESCE(group_concat(row_h, ','), '') FROM ( \
                SELECT hex(provider) || ':' || hex(scope) || ':' || hex(payload_json) AS row_h \
                FROM catalog_items WHERE tombstoned = 0 ORDER BY provider, scope, item_id);",
        )? {
            let mut p = row.split(':');
            let (Some(ph), Some(sh), Some(jh)) = (p.next(), p.next(), p.next()) else {
                return Err(storage_err("corrupt catalog_items hydration row"));
            };
            let (provider, scope, json) =
                (decode_hex_utf8(ph)?, decode_hex_utf8(sh)?, decode_hex_utf8(jh)?);
            let item: MediaItem = serde_json::from_str(&json)
                .map_err(|e| storage_err(format!("failed to decode MediaItem: {e}")))?;
            search_index.index(&composite_key(&provider, &scope, &item.id), &item.title);
            active_items.entry((provider, scope)).or_default().insert(item.id);
        }

        let mut active_epg: HashMap<ScopeKey, BTreeSet<EpgKey>> = HashMap::new();
        for row in query_hex_rows(
            &db,
            "SELECT COALESCE(group_concat(row_h, ','), '') FROM ( \
                SELECT hex(provider) || ':' || hex(day_utc) || ':' || hex(channel_id) \
                    || ':' || CAST(start_epoch_sec AS TEXT) || ':' || CAST(end_epoch_sec AS TEXT) AS row_h \
                FROM epg_entries WHERE tombstoned = 0 \
                ORDER BY provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec);",
        )? {
            let mut p = row.split(':');
            let (Some(ph), Some(dh), Some(ch), Some(ss), Some(es)) =
                (p.next(), p.next(), p.next(), p.next(), p.next())
            else {
                return Err(storage_err("corrupt epg_entries hydration row"));
            };
            let (provider, day_utc, channel_id) =
                (decode_hex_utf8(ph)?, decode_hex_utf8(dh)?, decode_hex_utf8(ch)?);
            let start = ss.parse::<u64>().map_err(|e| storage_err(format!("invalid start: {e}")))?;
            let end = es.parse::<u64>().map_err(|e| storage_err(format!("invalid end: {e}")))?;
            active_epg.entry((provider, day_utc)).or_default().insert((channel_id, start, end));
        }

        Ok(Self {
            db,
            state: Mutex::new(StoreState {
                revision,
                search_index,
                active_items,
                active_epg,
            }),
        })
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
        let (rev_i64, fetched_i64, ttl_i64) = (
            to_sql_i64(revision, "revision")?,
            to_sql_i64(freshness.fetched_at_epoch_sec, "fetched_at_epoch_sec")?,
            to_sql_i64(freshness.ttl_sec, "ttl_sec")?,
        );
        let (provider_sql, scope_sql, etag_sql) =
            (text_sql(&provider.0), text_sql(scope), opt_text_sql(freshness.etag.as_deref()));

        let mut sql = format!(
            "UPDATE catalog_meta SET revision = {rev_i64} WHERE id = 1;\n\
             UPDATE catalog_items SET tombstoned = 1, revision = {rev_i64} \
             WHERE provider = {provider_sql} AND scope = {scope_sql} AND tombstoned = 0;\n"
        );
        for item in dedup.values() {
            let json = serde_json::to_string(item)
                .map_err(|e| storage_err(format!("failed to encode MediaItem: {e}")))?;
            sql.push_str(&format!(
                "INSERT INTO catalog_items (provider, scope, item_id, title, payload_json, revision, tombstoned, fetched_at_epoch_sec, ttl_sec, etag) \
                 VALUES ({provider_sql}, {scope_sql}, {}, {}, {}, {rev_i64}, 0, {fetched_i64}, {ttl_i64}, {etag_sql}) \
                 ON CONFLICT(provider, scope, item_id) DO UPDATE SET \
                 title = excluded.title, payload_json = excluded.payload_json, revision = excluded.revision, \
                 tombstoned = 0, fetched_at_epoch_sec = excluded.fetched_at_epoch_sec, ttl_sec = excluded.ttl_sec, etag = excluded.etag;\n",
                text_sql(&item.id), text_sql(&item.title), text_sql(&json),
            ));
        }
        self.db.with_transaction(|tx| tx.execute_batch(&sql)).map_err(map_sqlite_err)?;

        let scope_key = (provider.0.clone(), scope.to_owned());
        let new_ids: BTreeSet<String> = dedup.keys().cloned().collect();
        let removed_ids: Vec<String> = state
            .active_items
            .get(&scope_key)
            .map(|old| old.iter().filter(|id| !new_ids.contains(*id)).cloned().collect())
            .unwrap_or_default();
        let tombstoned_count = removed_ids.len();
        for old_id in removed_ids {
            state.search_index.remove(&composite_key(&provider.0, scope, &old_id));
        }
        for item in dedup.values() {
            state.search_index.index(&composite_key(&provider.0, scope, &item.id), &item.title);
        }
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
        let (rev_i64, fetched_i64, ttl_i64) = (
            to_sql_i64(revision, "revision")?,
            to_sql_i64(freshness.fetched_at_epoch_sec, "fetched_at_epoch_sec")?,
            to_sql_i64(freshness.ttl_sec, "ttl_sec")?,
        );
        let (provider_sql, day_sql, etag_sql) =
            (text_sql(&provider.0), text_sql(day_utc), opt_text_sql(freshness.etag.as_deref()));

        let mut sql = format!(
            "UPDATE catalog_meta SET revision = {rev_i64} WHERE id = 1;\n\
             UPDATE epg_entries SET tombstoned = 1, revision = {rev_i64} \
             WHERE provider = {provider_sql} AND day_utc = {day_sql} AND tombstoned = 0;\n"
        );
        for entry in dedup.values() {
            let start_i64 = to_sql_i64(entry.start_epoch_sec, "start_epoch_sec")?;
            let end_i64 = to_sql_i64(entry.end_epoch_sec, "end_epoch_sec")?;
            let json = serde_json::to_string(entry)
                .map_err(|e| storage_err(format!("failed to encode EpgEntry: {e}")))?;
            sql.push_str(&format!(
                "INSERT INTO epg_entries (provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec, payload_json, revision, tombstoned, fetched_at_epoch_sec, ttl_sec, etag) \
                 VALUES ({provider_sql}, {day_sql}, {}, {start_i64}, {end_i64}, {}, {rev_i64}, 0, {fetched_i64}, {ttl_i64}, {etag_sql}) \
                 ON CONFLICT(provider, day_utc, channel_id, start_epoch_sec, end_epoch_sec) DO UPDATE SET \
                 payload_json = excluded.payload_json, revision = excluded.revision, tombstoned = 0, \
                 fetched_at_epoch_sec = excluded.fetched_at_epoch_sec, ttl_sec = excluded.ttl_sec, etag = excluded.etag;\n",
                text_sql(&entry.channel_id), text_sql(&json),
            ));
        }
        self.db.with_transaction(|tx| tx.execute_batch(&sql)).map_err(map_sqlite_err)?;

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
        Ok(BatchCommitReceipt { applied_count, tombstoned_count, revision })
    }
}

impl CatalogReadPort for SqliteCatalogStore {
    fn list_items(&self, provider: &ProviderId, scope: &str) -> Result<Vec<MediaItem>, DataError> {
        let sql = format!(
            "SELECT COALESCE(group_concat(h, ','), '') FROM ( \
                SELECT hex(payload_json) AS h FROM catalog_items \
                WHERE provider = {} AND scope = {} AND tombstoned = 0 ORDER BY item_id);",
            text_sql(&provider.0), text_sql(scope),
        );
        query_hex_rows(&self.db, &sql)?
            .into_iter()
            .map(|h| serde_json::from_str(&decode_hex_utf8(&h)?).map_err(|e| storage_err(format!("decode MediaItem: {e}"))))
            .collect()
    }

    fn get_item(
        &self,
        provider: &ProviderId,
        scope: &str,
        item_id: &str,
    ) -> Result<Option<MediaItem>, DataError> {
        let sql = format!(
            "SELECT COALESCE((SELECT hex(payload_json) FROM catalog_items \
                WHERE provider = {} AND scope = {} AND item_id = {} AND tombstoned = 0 LIMIT 1), '');",
            text_sql(&provider.0), text_sql(scope), text_sql(item_id),
        );
        let hex = self.db.query_string(&sql).map_err(map_sqlite_err)?;
        if hex.is_empty() {
            return Ok(None);
        }
        serde_json::from_str(&decode_hex_utf8(&hex)?)
            .map(Some)
            .map_err(|e| storage_err(format!("decode MediaItem: {e}")))
    }

    fn find_item_by_id(&self, item_id: &str) -> Result<Option<MediaItem>, DataError> {
        let sql = format!(
            "SELECT COALESCE((SELECT hex(payload_json) FROM catalog_items \
                WHERE item_id = {} AND tombstoned = 0 ORDER BY provider, scope LIMIT 1), '');",
            text_sql(item_id),
        );
        let hex = self.db.query_string(&sql).map_err(map_sqlite_err)?;
        if hex.is_empty() {
            return Ok(None);
        }
        serde_json::from_str(&decode_hex_utf8(&hex)?)
            .map(Some)
            .map_err(|e| storage_err(format!("decode MediaItem: {e}")))
    }

    fn list_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError> {
        let sql = format!(
            "SELECT COALESCE(group_concat(h, ','), '') FROM ( \
                SELECT hex(payload_json) AS h FROM epg_entries \
                WHERE provider = {} AND day_utc = {} AND channel_id = {} AND tombstoned = 0 \
                ORDER BY start_epoch_sec, end_epoch_sec);",
            text_sql(&provider.0), text_sql(day_utc), text_sql(channel_id),
        );
        query_hex_rows(&self.db, &sql)?
            .into_iter()
            .map(|h| serde_json::from_str(&decode_hex_utf8(&h)?).map_err(|e| storage_err(format!("decode EpgEntry: {e}"))))
            .collect()
    }
}

impl CatalogSearchPort for SqliteCatalogStore {
    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
        SqliteCatalogStore::search(self, query, limit)
    }
}

fn composite_key(provider: &str, scope: &str, item_id: &str) -> String {
    format!(
        "{}:{}:{}:{provider}{scope}{item_id}",
        provider.len(),
        scope.len(),
        item_id.len(),
    )
}

fn decode_composite_key(key: &str) -> Option<(&str, &str, &str)> {
    let (p_len, rest) = key.split_once(':')?;
    let (s_len, rest) = rest.split_once(':')?;
    let (i_len, payload) = rest.split_once(':')?;
    let p_len: usize = p_len.parse().ok()?;
    let s_len: usize = s_len.parse().ok()?;
    let i_len: usize = i_len.parse().ok()?;
    let ps_len = p_len.checked_add(s_len)?;
    let total_len = ps_len.checked_add(i_len)?;
    if payload.len() != total_len {
        return None;
    }
    let provider = payload.get(..p_len)?;
    let scope = payload.get(p_len..ps_len)?;
    let item_id = payload.get(ps_len..total_len)?;
    Some((provider, scope, item_id))
}

fn next_revision(current: u64) -> Result<u64, DataError> {
    current.checked_add(1).ok_or_else(|| storage_err("catalog revision overflow"))
}

fn to_sql_i64(value: u64, field: &str) -> Result<i64, DataError> {
    i64::try_from(value).map_err(|_| storage_err(format!("{field} overflows SQLite INTEGER")))
}

fn text_sql(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len() * 2 + 16);
    out.push_str("CAST(X'");
    for &b in value.as_bytes() {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out.push_str("' AS TEXT)");
    out
}

fn opt_text_sql(value: Option<&str>) -> String {
    value.map(text_sql).unwrap_or_else(|| "NULL".to_owned())
}

fn query_hex_rows(db: &SqliteDb, sql: &str) -> Result<Vec<String>, DataError> {
    let raw = db.query_string(sql).map_err(map_sqlite_err)?;
    if raw.is_empty() {
        Ok(Vec::new())
    } else {
        Ok(raw.split(',').map(str::to_owned).collect())
    }
}

fn decode_hex_utf8(hex: &str) -> Result<String, DataError> {
    let raw = hex.as_bytes();
    if raw.len() % 2 != 0 {
        return Err(storage_err("odd-length hex payload from SQLite"));
    }
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    for pair in raw.chunks_exact(2) {
        bytes.push((hex_nibble(pair[0])? << 4) | hex_nibble(pair[1])?);
    }
    String::from_utf8(bytes).map_err(|e| storage_err(format!("invalid UTF-8 from SQLite: {e}")))
}

fn hex_nibble(b: u8) -> Result<u8, DataError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(storage_err("invalid hex digit from SQLite")),
    }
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

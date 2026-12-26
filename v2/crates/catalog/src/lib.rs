//! Catalog read/search ports and thread-safe in-memory reference implementation.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

use contracts::data::{BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta};
use contracts::provider::{EpgEntry, MediaItem, ProviderId};
use search::{MemSearchIndex, SearchHit};

/// Read-only port for querying committed catalog items and EPG entries.
pub trait CatalogReadPort: Send + Sync {
    /// Lists all active media items for the given provider and scope.
    fn list_items(&self, provider: &ProviderId, scope: &str) -> Result<Vec<MediaItem>, DataError>;

    /// Retrieves a single active media item by ID for the given provider and scope.
    fn get_item(
        &self,
        provider: &ProviderId,
        scope: &str,
        item_id: &str,
    ) -> Result<Option<MediaItem>, DataError>;

    /// Retrieves an active media item by ID across all providers and scopes.
    fn find_item_by_id(&self, item_id: &str) -> Result<Option<MediaItem>, DataError>;

    /// Lists all active EPG entries for the given provider, channel, and UTC day.
    fn list_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError>;
}

/// Search port for querying active catalog items by title.
pub trait CatalogSearchPort: Send + Sync {
    /// Searches active catalog items matching `query`, returning up to `limit` hits.
    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError>;
}

type CatalogScopeKey = (ProviderId, String);
type EpgScopeKey = (ProviderId, String);
type EpgEntryKey = (String, u64, u64);

#[derive(Default)]
struct CatalogState {
    revision: u64,
    items: HashMap<CatalogScopeKey, BTreeMap<String, MediaItem>>,
    epg: HashMap<EpgScopeKey, BTreeMap<EpgEntryKey, EpgEntry>>,
    search_index: MemSearchIndex,
}

/// Thread-safe in-memory implementation of [CatalogIngestPort], [CatalogReadPort],
/// and [CatalogSearchPort].
#[derive(Default)]
pub struct MemCatalog {
    state: Mutex<CatalogState>,
}

impl MemCatalog {
    /// Creates an empty in-memory catalog.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_state(&self) -> Result<MutexGuard<'_, CatalogState>, DataError> {
        self.state.lock().map_err(|_| DataError::Storage {
            message: "catalog state lock poisoned".to_owned(),
        })
    }
}

fn next_revision(state: &mut CatalogState) -> Result<u64, DataError> {
    let rev = state.revision.checked_add(1).ok_or_else(|| DataError::Storage {
        message: "catalog revision overflow".to_owned(),
    })?;
    state.revision = rev;
    Ok(rev)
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
    Some((
        payload.get(..p_len)?,
        payload.get(p_len..ps_len)?,
        payload.get(ps_len..total_len)?,
    ))
}

impl CatalogIngestPort for MemCatalog {
    fn commit_catalog_batch(
        &self,
        provider: &ProviderId,
        scope: &str,
        batch: Vec<MediaItem>,
        freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        let _ = freshness;
        let mut next = BTreeMap::new();
        for item in batch {
            next.insert(item.id.clone(), item);
        }

        let mut state = self.lock_state()?;
        let revision = next_revision(&mut state)?;
        let key = (provider.clone(), scope.to_owned());
        let applied_count = next.len();

        let removed_ids: Vec<String> = state
            .items
            .get(&key)
            .map(|old| {
                old.keys()
                    .filter(|id| !next.contains_key(*id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let tombstoned_count = removed_ids.len();

        for old_id in removed_ids {
            state
                .search_index
                .remove(&composite_key(&provider.0, scope, &old_id));
        }
        for item in next.values() {
            state
                .search_index
                .index(&composite_key(&provider.0, scope, &item.id), &item.title);
        }
        state.items.insert(key, next);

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
        let _ = freshness;
        let mut next = BTreeMap::new();
        for entry in batch {
            let key = (
                entry.channel_id.clone(),
                entry.start_epoch_sec,
                entry.end_epoch_sec,
            );
            next.insert(key, entry);
        }

        let mut state = self.lock_state()?;
        let revision = next_revision(&mut state)?;
        let key = (provider.clone(), day_utc.to_owned());
        let applied_count = next.len();
        let tombstoned_count = state
            .epg
            .insert(key, next)
            .map(|old| {
                let current = state
                    .epg
                    .get(&(provider.clone(), day_utc.to_owned()))
                    .expect("just inserted EPG scope");
                old.keys().filter(|k| !current.contains_key(*k)).count()
            })
            .unwrap_or(0);

        Ok(BatchCommitReceipt {
            applied_count,
            tombstoned_count,
            revision,
        })
    }
}

impl CatalogReadPort for MemCatalog {
    fn list_items(&self, provider: &ProviderId, scope: &str) -> Result<Vec<MediaItem>, DataError> {
        let state = self.lock_state()?;
        let key = (provider.clone(), scope.to_owned());
        Ok(state
            .items
            .get(&key)
            .map(|items| items.values().cloned().collect())
            .unwrap_or_default())
    }

    fn get_item(
        &self,
        provider: &ProviderId,
        scope: &str,
        item_id: &str,
    ) -> Result<Option<MediaItem>, DataError> {
        let state = self.lock_state()?;
        let key = (provider.clone(), scope.to_owned());
        Ok(state
            .items
            .get(&key)
            .and_then(|items| items.get(item_id).cloned()))
    }

    fn find_item_by_id(&self, item_id: &str) -> Result<Option<MediaItem>, DataError> {
        let state = self.lock_state()?;
        Ok(state
            .items
            .iter()
            .filter_map(|(key, items)| items.get(item_id).map(|item| (key, item)))
            .min_by(|(a, _), (b, _)| a.0.0.cmp(&b.0.0).then_with(|| a.1.cmp(&b.1)))
            .map(|(_, item)| item.clone()))
    }

    fn list_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError> {
        let state = self.lock_state()?;
        let key = (provider.clone(), day_utc.to_owned());
        Ok(state
            .epg
            .get(&key)
            .map(|entries| {
                entries
                    .values()
                    .filter(|entry| entry.channel_id == channel_id)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default())
    }
}

impl CatalogSearchPort for MemCatalog {
    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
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
}

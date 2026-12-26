//! Catalog read port and thread-safe in-memory reference implementation.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

use contracts::data::{BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta};
use contracts::provider::{EpgEntry, MediaItem, ProviderId};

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

    /// Lists all active EPG entries for the given provider, channel, and UTC day.
    fn list_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError>;
}

type CatalogScopeKey = (ProviderId, String);
type EpgScopeKey = (ProviderId, String);
type EpgEntryKey = (String, u64, u64);

#[derive(Default)]
struct CatalogState {
    revision: u64,
    items: HashMap<CatalogScopeKey, BTreeMap<String, MediaItem>>,
    epg: HashMap<EpgScopeKey, BTreeMap<EpgEntryKey, EpgEntry>>,
}

/// Thread-safe in-memory implementation of [CatalogIngestPort] and [CatalogReadPort].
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
        let tombstoned_count = state
            .items
            .insert(key, next)
            .map(|old| {
                let current = state
                    .items
                    .get(&(provider.clone(), scope.to_owned()))
                    .expect("just inserted catalog scope");
                old.keys().filter(|id| !current.contains_key(*id)).count()
            })
            .unwrap_or(0);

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

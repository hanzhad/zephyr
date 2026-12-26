//! Data-plane composition bundle wiring catalog, user state, secret vault,
//! asset lookup, and Unicode search with allowlist-guarded secret access.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

use bytes::Bytes;
use catalog::{CatalogReadPort, CatalogSearchPort};
use contracts::common::{AssetId, AssetVariant, DeviceId};
use contracts::data::{
    AssetLookupPort, BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta,
    ScopedSecretVault, SecretValue, UserStatePort, WatchProgress,
};
use contracts::provider::{EpgEntry, MediaItem, ProviderId};
use search::{MemSearchIndex, SearchHit};

type ScopeKey = (ProviderId, String);

struct SearchState {
    index: MemSearchIndex,
    scope_ids: HashMap<ScopeKey, HashSet<String>>,
    last_revision: HashMap<ScopeKey, u64>,
}

fn encode_search_key(provider: &str, scope: &str, item_id: &str) -> String {
    format!(
        "{}:{}:{}:{provider}{scope}{item_id}",
        provider.len(),
        scope.len(),
        item_id.len(),
    )
}

#[cfg(test)]
fn decode_search_key(key: &str) -> Option<&str> {
    let (p_len_str, rest) = key.split_once(':')?;
    let (s_len_str, rest) = rest.split_once(':')?;
    let (i_len_str, payload) = rest.split_once(':')?;
    let p_len: usize = p_len_str.parse().ok()?;
    let s_len: usize = s_len_str.parse().ok()?;
    let i_len: usize = i_len_str.parse().ok()?;
    let id_start = p_len.checked_add(s_len)?;
    let id_end = id_start.checked_add(i_len)?;
    if id_end != payload.len() {
        return None;
    }
    payload.get(id_start..id_end)
}

/// Composed data-plane facade implementing catalog, user-state, vault, asset,
/// and search operations over injected ports.
pub struct DataBundle<C, U, V, A> {
    catalog: C,
    user_state: U,
    vault: V,
    assets: A,
    search: Mutex<SearchState>,
    allowed_scopes: HashSet<String>,
}

impl<C, U, V, A> DataBundle<C, U, V, A>
where
    C: CatalogIngestPort + CatalogReadPort,
    U: UserStatePort,
    V: ScopedSecretVault,
    A: AssetLookupPort,
{
    /// Creates a new [`DataBundle`] from injected data-plane ports, a search index,
    /// and the set of vault scopes permitted for secret operations.
    pub fn new(
        catalog: C,
        user_state: U,
        vault: V,
        assets: A,
        search: MemSearchIndex,
        allowed_scopes: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            catalog,
            user_state,
            vault,
            assets,
            search: Mutex::new(SearchState {
                index: search,
                scope_ids: HashMap::new(),
                last_revision: HashMap::new(),
            }),
            allowed_scopes: allowed_scopes.into_iter().collect(),
        }
    }

    #[cfg(test)]
    fn search_local_index(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let mut hits = self.lock_search().index.search(query, limit);
        for hit in &mut hits {
            if let Some(item_id) = decode_search_key(&hit.id) {
                hit.id = item_id.to_owned();
            }
        }
        hits
    }

    /// Returns `true` if `scope` is permitted for secret vault access.
    pub fn is_scope_allowed(&self, scope: &str) -> bool {
        self.allowed_scopes.contains(scope)
    }

    fn check_scope(&self, scope: &str) -> Result<(), DataError> {
        if self.is_scope_allowed(scope) {
            Ok(())
        } else {
            Err(DataError::AllowlistBlocked {
                host: scope.to_owned(),
            })
        }
    }

    fn lock_search(&self) -> MutexGuard<'_, SearchState> {
        self.search
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<C, U, V, A> DataBundle<C, U, V, A>
where
    C: CatalogSearchPort,
{
    /// Searches catalog titles matching `query`, returning up to `limit` hits.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
        self.catalog.search(query, limit)
    }
}

impl<C, U, V, A> CatalogIngestPort for DataBundle<C, U, V, A>
where
    C: CatalogIngestPort + CatalogReadPort,
    U: UserStatePort,
    V: ScopedSecretVault,
    A: AssetLookupPort,
{
    fn commit_catalog_batch(
        &self,
        provider: &ProviderId,
        scope: &str,
        batch: Vec<MediaItem>,
        freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        let next_entries: Vec<(String, String)> = batch
            .iter()
            .map(|item| {
                (
                    encode_search_key(&provider.0, scope, &item.id),
                    item.title.clone(),
                )
            })
            .collect();

        let receipt = self
            .catalog
            .commit_catalog_batch(provider, scope, batch, freshness)?;

        let mut state = self.lock_search();
        let key = (provider.clone(), scope.to_owned());
        if let Some(&last_rev) = state.last_revision.get(&key) {
            if receipt.revision <= last_rev {
                return Ok(receipt);
            }
        }
        state.last_revision.insert(key.clone(), receipt.revision);

        let new_keys: HashSet<String> = next_entries
            .iter()
            .map(|(encoded_key, _)| encoded_key.clone())
            .collect();
        let prev_keys = state.scope_ids.insert(key, new_keys.clone());

        if let Some(old_keys) = prev_keys {
            for old_key in old_keys {
                if !new_keys.contains(&old_key) {
                    state.index.remove(&old_key);
                }
            }
        }

        for (encoded_key, title) in next_entries {
            state.index.index(&encoded_key, &title);
        }

        Ok(receipt)
    }

    fn commit_epg_batch(
        &self,
        provider: &ProviderId,
        day_utc: &str,
        batch: Vec<EpgEntry>,
        freshness: FreshnessMeta,
    ) -> Result<BatchCommitReceipt, DataError> {
        self.catalog
            .commit_epg_batch(provider, day_utc, batch, freshness)
    }
}

impl<C, U, V, A> CatalogReadPort for DataBundle<C, U, V, A>
where
    C: CatalogIngestPort + CatalogReadPort,
    U: UserStatePort,
    V: ScopedSecretVault,
    A: AssetLookupPort,
{
    fn list_items(&self, provider: &ProviderId, scope: &str) -> Result<Vec<MediaItem>, DataError> {
        self.catalog.list_items(provider, scope)
    }

    fn get_item(
        &self,
        provider: &ProviderId,
        scope: &str,
        item_id: &str,
    ) -> Result<Option<MediaItem>, DataError> {
        self.catalog.get_item(provider, scope, item_id)
    }

    fn find_item_by_id(&self, item_id: &str) -> Result<Option<MediaItem>, DataError> {
        self.catalog.find_item_by_id(item_id)
    }

    fn list_epg(
        &self,
        provider: &ProviderId,
        channel_id: &str,
        day_utc: &str,
    ) -> Result<Vec<EpgEntry>, DataError> {
        self.catalog.list_epg(provider, channel_id, day_utc)
    }
}

impl<C, U, V, A> UserStatePort for DataBundle<C, U, V, A>
where
    C: CatalogIngestPort + CatalogReadPort,
    U: UserStatePort,
    V: ScopedSecretVault,
    A: AssetLookupPort,
{
    fn upsert_watch_progress(&self, progress: WatchProgress, flush: bool) -> Result<(), DataError> {
        self.user_state.upsert_watch_progress(progress, flush)
    }

    fn get_watch_progress(&self, media_id: &str) -> Result<Option<WatchProgress>, DataError> {
        self.user_state.get_watch_progress(media_id)
    }

    fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError> {
        self.user_state.preferred_audio_device()
    }

    fn set_preferred_audio_device(&self, device_id: Option<DeviceId>) -> Result<(), DataError> {
        self.user_state.set_preferred_audio_device(device_id)
    }
}

impl<C, U, V, A> ScopedSecretVault for DataBundle<C, U, V, A>
where
    C: CatalogIngestPort + CatalogReadPort,
    U: UserStatePort,
    V: ScopedSecretVault,
    A: AssetLookupPort,
{
    fn get_secret(&self, scope: &str, key: &str) -> Result<Option<SecretValue>, DataError> {
        self.check_scope(scope)?;
        self.vault.get_secret(scope, key)
    }

    fn put_secret(&self, scope: &str, key: &str, value: SecretValue) -> Result<(), DataError> {
        self.check_scope(scope)?;
        self.vault.put_secret(scope, key, value)
    }

    fn delete_secret(&self, scope: &str, key: &str) -> Result<(), DataError> {
        self.check_scope(scope)?;
        self.vault.delete_secret(scope, key)
    }
}

impl<C, U, V, A> AssetLookupPort for DataBundle<C, U, V, A>
where
    C: CatalogIngestPort + CatalogReadPort,
    U: UserStatePort,
    V: ScopedSecretVault,
    A: AssetLookupPort,
{
    fn lookup_asset(&self, id: &AssetId, variant: AssetVariant) -> Result<Option<Bytes>, DataError> {
        self.assets.lookup_asset(id, variant)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    use contracts::provider::{DrmScheme, MediaKind};

    struct ScriptedRevisionCatalog {
        revisions: Mutex<VecDeque<u64>>,
    }

    impl ScriptedRevisionCatalog {
        fn new(revisions: impl IntoIterator<Item = u64>) -> Self {
            Self {
                revisions: Mutex::new(revisions.into_iter().collect()),
            }
        }
    }

    impl CatalogIngestPort for ScriptedRevisionCatalog {
        fn commit_catalog_batch(
            &self,
            _provider: &ProviderId,
            _scope: &str,
            batch: Vec<MediaItem>,
            _freshness: FreshnessMeta,
        ) -> Result<BatchCommitReceipt, DataError> {
            let revision = self
                .revisions
                .lock()
                .expect("revisions mutex")
                .pop_front()
                .expect("scripted revision available");
            Ok(BatchCommitReceipt {
                applied_count: batch.len(),
                tombstoned_count: 0,
                revision,
            })
        }

        fn commit_epg_batch(
            &self,
            _provider: &ProviderId,
            _day_utc: &str,
            _batch: Vec<EpgEntry>,
            _freshness: FreshnessMeta,
        ) -> Result<BatchCommitReceipt, DataError> {
            unreachable!("not used in search sync unit tests")
        }
    }

    impl CatalogReadPort for ScriptedRevisionCatalog {
        fn list_items(
            &self,
            _provider: &ProviderId,
            _scope: &str,
        ) -> Result<Vec<MediaItem>, DataError> {
            Ok(Vec::new())
        }

        fn get_item(
            &self,
            _provider: &ProviderId,
            _scope: &str,
            _item_id: &str,
        ) -> Result<Option<MediaItem>, DataError> {
            Ok(None)
        }

        fn find_item_by_id(&self, _item_id: &str) -> Result<Option<MediaItem>, DataError> {
            Ok(None)
        }

        fn list_epg(
            &self,
            _provider: &ProviderId,
            _channel_id: &str,
            _day_utc: &str,
        ) -> Result<Vec<EpgEntry>, DataError> {
            Ok(Vec::new())
        }
    }

    struct NoopUserState;

    impl UserStatePort for NoopUserState {
        fn upsert_watch_progress(
            &self,
            _progress: WatchProgress,
            _flush: bool,
        ) -> Result<(), DataError> {
            Ok(())
        }

        fn get_watch_progress(&self, _media_id: &str) -> Result<Option<WatchProgress>, DataError> {
            Ok(None)
        }

        fn preferred_audio_device(&self) -> Result<Option<DeviceId>, DataError> {
            Ok(None)
        }

        fn set_preferred_audio_device(
            &self,
            _device_id: Option<DeviceId>,
        ) -> Result<(), DataError> {
            Ok(())
        }
    }

    struct NoopVault;

    impl ScopedSecretVault for NoopVault {
        fn get_secret(&self, _scope: &str, _key: &str) -> Result<Option<SecretValue>, DataError> {
            Ok(None)
        }

        fn put_secret(
            &self,
            _scope: &str,
            _key: &str,
            _value: SecretValue,
        ) -> Result<(), DataError> {
            Ok(())
        }

        fn delete_secret(&self, _scope: &str, _key: &str) -> Result<(), DataError> {
            Ok(())
        }
    }

    struct NoopAssets;

    impl AssetLookupPort for NoopAssets {
        fn lookup_asset(
            &self,
            _id: &AssetId,
            _variant: AssetVariant,
        ) -> Result<Option<Bytes>, DataError> {
            Ok(None)
        }
    }

    fn freshness() -> FreshnessMeta {
        FreshnessMeta {
            fetched_at_epoch_sec: 1_700_000_000,
            ttl_sec: 300,
            etag: None,
        }
    }

    fn item(provider: &ProviderId, id: &str, title: &str) -> MediaItem {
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

    #[test]
    fn encode_decode_search_key_handles_delimiters_and_unicode() {
        let encoded = encode_search_key("prov:a", "scope:b:c", "id:ї:1");
        assert_eq!(decode_search_key(&encoded), Some("id:ї:1"));
        assert_eq!(decode_search_key("plain-id"), None);
    }

    #[test]
    fn cross_scope_shared_id_keeps_other_scope_searchable_after_tombstone() {
        let bundle = DataBundle::new(
            ScriptedRevisionCatalog::new([1, 2, 3]),
            NoopUserState,
            NoopVault,
            NoopAssets,
            MemSearchIndex::new(),
            Vec::<String>::new(),
        );
        let provider_a = ProviderId("provider-alpha".to_owned());
        let provider_b = ProviderId("provider-beta".to_owned());

        bundle
            .commit_catalog_batch(
                &provider_a,
                "default",
                vec![item(&provider_a, "1", "Alpha News")],
                freshness(),
            )
            .expect("commit scope A");
        bundle
            .commit_catalog_batch(
                &provider_b,
                "default",
                vec![item(&provider_b, "1", "Beta Sports")],
                freshness(),
            )
            .expect("commit scope B");

        let alpha_before = bundle.search_local_index("alpha news", 10);
        assert_eq!(alpha_before.len(), 1);
        assert_eq!(alpha_before[0].id, "1");
        assert_eq!(alpha_before[0].title, "Alpha News");

        let beta_before = bundle.search_local_index("beta sports", 10);
        assert_eq!(beta_before.len(), 1);
        assert_eq!(beta_before[0].id, "1");
        assert_eq!(beta_before[0].title, "Beta Sports");

        // Tombstone id="1" in scope B.
        bundle
            .commit_catalog_batch(&provider_b, "default", Vec::new(), freshness())
            .expect("tombstone scope B");

        let alpha_after = bundle.search_local_index("alpha news", 10);
        assert_eq!(alpha_after.len(), 1);
        assert_eq!(alpha_after[0].id, "1");
        assert_eq!(alpha_after[0].title, "Alpha News");

        assert!(
            bundle.search_local_index("beta sports", 10).is_empty(),
            "tombstoned scope B title must not remain searchable"
        );
    }

    #[test]
    fn stale_receipt_revision_is_ignored_without_regressing_index() {
        let bundle = DataBundle::new(
            ScriptedRevisionCatalog::new([5, 4, 5, 6]),
            NoopUserState,
            NoopVault,
            NoopAssets,
            MemSearchIndex::new(),
            Vec::<String>::new(),
        );
        let provider = ProviderId("provider-alpha".to_owned());

        bundle
            .commit_catalog_batch(
                &provider,
                "default",
                vec![item(&provider, "m1", "Newer Title")],
                freshness(),
            )
            .expect("commit rev 5");
        // Older revision must be ignored.
        bundle
            .commit_catalog_batch(
                &provider,
                "default",
                vec![item(&provider, "m1", "Older Title")],
                freshness(),
            )
            .expect("commit stale rev 4");
        // Equal revision must also be ignored.
        bundle
            .commit_catalog_batch(
                &provider,
                "default",
                vec![item(&provider, "m2", "Equal Rev Title")],
                freshness(),
            )
            .expect("commit duplicate rev 5");

        let hits = bundle.search_local_index("newer title", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "m1");
        assert_eq!(hits[0].title, "Newer Title");
        assert!(bundle.search_local_index("older title", 10).is_empty());
        assert!(bundle.search_local_index("equal rev title", 10).is_empty());

        // Newer revision advances the index normally.
        bundle
            .commit_catalog_batch(
                &provider,
                "default",
                vec![item(&provider, "m1", "Newest Title")],
                freshness(),
            )
            .expect("commit rev 6");

        let newest = bundle.search_local_index("newest title", 10);
        assert_eq!(newest.len(), 1);
        assert_eq!(newest[0].id, "m1");
        assert!(bundle.search_local_index("newer title", 10).is_empty());
    }
}

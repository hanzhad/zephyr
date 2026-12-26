//! Data-plane composition bundle wiring catalog, user state, secret vault,
//! asset lookup, and delegated catalog search with allowlist-guarded secret access.

use std::collections::HashSet;

use bytes::Bytes;
use catalog::{CatalogReadPort, CatalogSearchPort};
use contracts::common::{AssetId, AssetVariant, DeviceId};
use contracts::data::{
    AssetLookupPort, BatchCommitReceipt, CatalogIngestPort, DataError, FreshnessMeta,
    ScopedSecretVault, SecretValue, UserStatePort, WatchProgress,
};
use contracts::provider::{EpgEntry, MediaItem, ProviderId};
use search::{MemSearchIndex, SearchHit};

/// Composed data-plane facade implementing catalog, user-state, vault, asset,
/// and search operations over injected ports.
pub struct DataBundle<C, U, V, A> {
    catalog: C,
    user_state: U,
    vault: V,
    assets: A,
    allowed_scopes: HashSet<String>,
}

impl<C, U, V, A> DataBundle<C, U, V, A>
where
    C: CatalogIngestPort + CatalogReadPort + CatalogSearchPort,
    U: UserStatePort,
    V: ScopedSecretVault,
    A: AssetLookupPort,
{
    /// Creates a new [`DataBundle`] from injected data-plane ports and the set
    /// of vault scopes permitted for secret operations.
    ///
    /// Search queries are delegated directly to [`CatalogSearchPort`]. The
    /// legacy `search` parameter is retained for constructor compatibility.
    pub fn new(
        catalog: C,
        user_state: U,
        vault: V,
        assets: A,
        _search: MemSearchIndex,
        allowed_scopes: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            catalog,
            user_state,
            vault,
            assets,
            allowed_scopes: allowed_scopes.into_iter().collect(),
        }
    }

    /// Searches indexed catalog titles matching `query`, returning up to `limit` hits.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        self.catalog.search(query, limit).unwrap_or_default()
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
}

impl<C, U, V, A> CatalogIngestPort for DataBundle<C, U, V, A>
where
    C: CatalogIngestPort + CatalogReadPort + CatalogSearchPort,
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
        self.catalog
            .commit_catalog_batch(provider, scope, batch, freshness)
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
    C: CatalogIngestPort + CatalogReadPort + CatalogSearchPort,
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

impl<C, U, V, A> CatalogSearchPort for DataBundle<C, U, V, A>
where
    C: CatalogIngestPort + CatalogReadPort + CatalogSearchPort,
    U: UserStatePort,
    V: ScopedSecretVault,
    A: AssetLookupPort,
{
    fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
        self.catalog.search(query, limit)
    }
}

impl<C, U, V, A> UserStatePort for DataBundle<C, U, V, A>
where
    C: CatalogIngestPort + CatalogReadPort + CatalogSearchPort,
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
    C: CatalogIngestPort + CatalogReadPort + CatalogSearchPort,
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
    C: CatalogIngestPort + CatalogReadPort + CatalogSearchPort,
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
    use std::sync::{Arc, Mutex};

    struct StubCatalog {
        calls: Arc<Mutex<Vec<(String, usize)>>>,
        canned: Vec<SearchHit>,
    }

    impl CatalogIngestPort for StubCatalog {
        fn commit_catalog_batch(
            &self,
            _provider: &ProviderId,
            _scope: &str,
            batch: Vec<MediaItem>,
            _freshness: FreshnessMeta,
        ) -> Result<BatchCommitReceipt, DataError> {
            Ok(BatchCommitReceipt {
                applied_count: batch.len(),
                tombstoned_count: 0,
                revision: 1,
            })
        }

        fn commit_epg_batch(
            &self,
            _provider: &ProviderId,
            _day_utc: &str,
            _batch: Vec<EpgEntry>,
            _freshness: FreshnessMeta,
        ) -> Result<BatchCommitReceipt, DataError> {
            Ok(BatchCommitReceipt {
                applied_count: 0,
                tombstoned_count: 0,
                revision: 1,
            })
        }
    }

    impl CatalogReadPort for StubCatalog {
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

    impl CatalogSearchPort for StubCatalog {
        fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, DataError> {
            self.calls
                .lock()
                .expect("calls mutex")
                .push((query.to_owned(), limit));
            Ok(self.canned.clone())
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

    #[test]
    fn data_bundle_delegates_search_via_catalog_search_port() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let expected = vec![SearchHit {
            id: "hit-1".to_owned(),
            title: "Sample".to_owned(),
            score: 100,
        }];
        let bundle = DataBundle::new(
            StubCatalog {
                calls: Arc::clone(&calls),
                canned: expected.clone(),
            },
            NoopUserState,
            NoopVault,
            NoopAssets,
            MemSearchIndex::new(),
            Vec::<String>::new(),
        );

        let hits = CatalogSearchPort::search(&bundle, "sample", 5).expect("search");
        assert_eq!(hits, expected);
        assert_eq!(
            *calls.lock().expect("calls mutex"),
            vec![("sample".to_owned(), 5)]
        );
    }
}

//! Data-plane composition bundle wiring catalog, user state, secret vault,
//! asset lookup, and Unicode search with allowlist-guarded secret access.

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


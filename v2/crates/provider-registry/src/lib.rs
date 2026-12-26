//! Provider registry routing requests by `ProviderId` over `Arc<dyn MediaProvider>`.

use std::collections::HashMap;
use std::sync::Arc;

use contracts::provider::{MediaProvider, ProviderError, ProviderId};

/// In-memory registry mapping `ProviderId` to registered `MediaProvider` instances.
#[derive(Default)]
pub struct ProviderRegistry {
    providers: HashMap<ProviderId, Arc<dyn MediaProvider>>,
}

impl ProviderRegistry {
    /// Creates an empty provider registry.
    pub fn new() -> Self {
        Self {
            providers: HashMap::new(),
        }
    }

    /// Registers a provider, replacing any existing entry with the same `ProviderId`.
    pub fn register(&mut self, provider: Arc<dyn MediaProvider>) {
        let id = provider.provider_id().clone();
        self.providers.insert(id, provider);
    }

    /// Looks up a registered provider by `ProviderId`.
    pub fn get(&self, id: &ProviderId) -> Result<Arc<dyn MediaProvider>, ProviderError> {
        self.providers
            .get(id)
            .cloned()
            .ok_or_else(|| ProviderError::NotFound {
                resource: id.0.clone(),
            })
    }

    /// Lists all registered provider IDs in deterministic sorted order.
    pub fn list_ids(&self) -> Vec<ProviderId> {
        let mut ids: Vec<ProviderId> = self.providers.keys().cloned().collect();
        ids.sort_by(|a, b| a.0.cmp(&b.0));
        ids
    }
}

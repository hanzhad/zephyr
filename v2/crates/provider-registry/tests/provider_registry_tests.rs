use std::sync::Arc;

use contracts::provider::{
    DrmScheme, EpgEntry, MediaItem, MediaKind, MediaProvider, ProviderCapabilities, ProviderError,
    ProviderId, ResolvedStream,
};
use provider_registry::ProviderRegistry;

struct StubProvider {
    id: ProviderId,
    stream_base_url: String,
}

impl StubProvider {
    fn new(id: &str, stream_base_url: &str) -> Self {
        Self {
            id: ProviderId(id.to_string()),
            stream_base_url: stream_base_url.to_string(),
        }
    }
}

impl MediaProvider for StubProvider {
    fn provider_id(&self) -> &ProviderId {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_live: true,
            supports_vod: true,
            supports_epg: false,
            allowed_asset_hosts: vec![],
            supported_drm: vec![DrmScheme::None],
        }
    }

    fn fetch_catalog(&self, _scope: &str) -> Result<Vec<MediaItem>, ProviderError> {
        Ok(vec![MediaItem {
            id: format!("{}-item-1", self.id.0),
            provider: self.id.clone(),
            kind: MediaKind::LiveChannel,
            title: format!("{} Channel", self.id.0),
            category: None,
            poster_asset: None,
            duration_sec: None,
            drm_scheme: DrmScheme::None,
        }])
    }

    fn fetch_epg(&self, channel_id: &str, _day_utc: &str) -> Result<Vec<EpgEntry>, ProviderError> {
        Err(ProviderError::NotFound {
            resource: channel_id.to_string(),
        })
    }

    fn resolve_stream(&self, media_id: &str) -> Result<ResolvedStream, ProviderError> {
        Ok(ResolvedStream {
            media_id: media_id.to_string(),
            uri: format!("{}/{media_id}.m3u8", self.stream_base_url),
            drm_scheme: DrmScheme::None,
            expires_at_epoch_sec: None,
            is_live: true,
        })
    }
}

#[test]
fn new_registry_is_empty_and_returns_not_found() {
    let registry = ProviderRegistry::new();
    assert!(
        registry.list_ids().is_empty(),
        "newly constructed ProviderRegistry must have no registered providers"
    );

    let unknown = ProviderId("unknown".to_string());
    let err = match registry.get(&unknown) {
        Ok(_) => panic!("expected ProviderError::NotFound for unknown provider"),
        Err(err) => err,
    };
    assert!(
        matches!(&err, ProviderError::NotFound { resource } if resource.contains("unknown")),
        "expected ProviderError::NotFound referencing 'unknown', got {err:?}"
    );
}

#[test]
fn register_and_get_routes_to_matching_provider() {
    let mut registry = ProviderRegistry::new();
    let alpha_id = ProviderId("alpha".to_string());
    let beta_id = ProviderId("beta".to_string());

    let alpha: Arc<dyn MediaProvider> = Arc::new(StubProvider::new("alpha", "https://alpha.test"));
    let beta: Arc<dyn MediaProvider> = Arc::new(StubProvider::new("beta", "https://beta.test"));

    registry.register(Arc::clone(&alpha));
    registry.register(Arc::clone(&beta));

    let fetched_alpha = registry
        .get(&alpha_id)
        .expect("registered alpha provider must be retrievable");
    assert_eq!(fetched_alpha.provider_id(), &alpha_id);
    assert!(
        Arc::ptr_eq(&alpha, &fetched_alpha),
        "registry must return the registered Arc<dyn MediaProvider> instance"
    );
    assert_eq!(
        fetched_alpha
            .resolve_stream("item-1")
            .expect("alpha stream resolution must succeed")
            .uri,
        "https://alpha.test/item-1.m3u8"
    );

    let fetched_beta = registry
        .get(&beta_id)
        .expect("registered beta provider must be retrievable");
    assert_eq!(fetched_beta.provider_id(), &beta_id);
    assert!(
        Arc::ptr_eq(&beta, &fetched_beta),
        "registry must return the registered Arc<dyn MediaProvider> instance"
    );
    assert_eq!(
        fetched_beta
            .resolve_stream("item-1")
            .expect("beta stream resolution must succeed")
            .uri,
        "https://beta.test/item-1.m3u8"
    );
}

#[test]
fn list_ids_contains_all_registered_providers() {
    let mut registry = ProviderRegistry::new();
    let ids = [
        ProviderId("alpha".to_string()),
        ProviderId("beta".to_string()),
        ProviderId("gamma".to_string()),
    ];

    for id in &ids {
        registry.register(Arc::new(StubProvider::new(
            &id.0,
            &format!("https://{}.test", id.0),
        )));
    }

    let listed = registry.list_ids();
    assert_eq!(
        listed.len(),
        ids.len(),
        "list_ids must return exactly one entry per registered provider"
    );
    for id in &ids {
        assert!(
            listed.contains(id),
            "list_ids must contain registered provider {id:?}, got {listed:?}"
        );
    }
}

#[test]
fn get_unknown_provider_from_populated_registry_returns_not_found() {
    let mut registry = ProviderRegistry::new();
    registry.register(Arc::new(StubProvider::new("alpha", "https://alpha.test")));

    let missing = ProviderId("missing".to_string());
    let err = match registry.get(&missing) {
        Ok(_) => panic!("expected ProviderError::NotFound for missing provider"),
        Err(err) => err,
    };
    assert!(
        matches!(&err, ProviderError::NotFound { resource } if resource.contains("missing")),
        "expected ProviderError::NotFound referencing 'missing', got {err:?}"
    );
}

#[test]
fn re_registering_same_provider_id_replaces_entry() {
    let mut registry = ProviderRegistry::new();
    let alpha_id = ProviderId("alpha".to_string());

    let old_alpha: Arc<dyn MediaProvider> =
        Arc::new(StubProvider::new("alpha", "https://old.alpha.test"));
    let new_alpha: Arc<dyn MediaProvider> =
        Arc::new(StubProvider::new("alpha", "https://new.alpha.test"));

    registry.register(old_alpha);
    registry.register(Arc::clone(&new_alpha));

    assert_eq!(
        registry.list_ids().len(),
        1,
        "re-registering an existing ProviderId must not duplicate list_ids"
    );

    let fetched = registry
        .get(&alpha_id)
        .expect("re-registered provider must still be retrievable");
    assert!(
        Arc::ptr_eq(&new_alpha, &fetched),
        "re-registering a ProviderId must route to the latest provider instance"
    );
    assert_eq!(
        fetched
            .resolve_stream("item-1")
            .expect("replacement stream resolution must succeed")
            .uri,
        "https://new.alpha.test/item-1.m3u8"
    );
}

#[test]
fn registries_are_isolated_no_global_singleton() {
    let mut reg_a = ProviderRegistry::new();
    let mut reg_b = ProviderRegistry::new();

    let alpha_id = ProviderId("alpha".to_string());
    let beta_id = ProviderId("beta".to_string());

    reg_a.register(Arc::new(StubProvider::new("alpha", "https://alpha.test")));
    reg_b.register(Arc::new(StubProvider::new("beta", "https://beta.test")));

    assert!(reg_a.get(&alpha_id).is_ok());
    assert!(matches!(
        reg_a.get(&beta_id),
        Err(ProviderError::NotFound { .. })
    ));

    assert!(reg_b.get(&beta_id).is_ok());
    assert!(matches!(
        reg_b.get(&alpha_id),
        Err(ProviderError::NotFound { .. })
    ));
}

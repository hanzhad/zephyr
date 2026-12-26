//! Kernel <-> Data layer contract verification harness.

use contracts::common::{AssetId, DeviceId};
use contracts::data::{
    CatalogIngestPort, FreshnessMeta, ScopedSecretVault, SecretValue, UserStatePort, WatchProgress,
};
use contracts::provider::{DrmScheme, EpgEntry, MediaItem, MediaKind, ProviderId};

/// Verifies atomic catalog and EPG batch commit invariants against a [CatalogIngestPort].
///
/// Panics on any contract violation.
pub fn verify_catalog_and_epg_batches<C: CatalogIngestPort>(catalog: &C) {
    let provider = ProviderId("contract-test-provider".to_owned());
    let freshness = FreshnessMeta {
        fetched_at_epoch_sec: 1_700_000_000,
        ttl_sec: 300,
        etag: Some("etag-v1".to_owned()),
    };

    let catalog_batch = vec![
        MediaItem {
            id: "chan-1".to_owned(),
            provider: provider.clone(),
            kind: MediaKind::LiveChannel,
            title: "Test Channel 1".to_owned(),
            category: Some("News".to_owned()),
            poster_asset: Some(AssetId("asset-chan-1".to_owned())),
            duration_sec: None,
            drm_scheme: DrmScheme::None,
        },
        MediaItem {
            id: "movie-1".to_owned(),
            provider: provider.clone(),
            kind: MediaKind::Movie,
            title: "Test Movie 1".to_owned(),
            category: Some("Drama".to_owned()),
            poster_asset: Some(AssetId("asset-movie-1".to_owned())),
            duration_sec: Some(5_400),
            drm_scheme: DrmScheme::None,
        },
    ];
    let catalog_expected_len = catalog_batch.len();

    let catalog_receipt = catalog
        .commit_catalog_batch(&provider, "default", catalog_batch, freshness.clone())
        .expect("commit_catalog_batch must succeed for a valid non-empty batch");
    assert_eq!(
        catalog_receipt.applied_count, catalog_expected_len,
        "commit_catalog_batch applied_count must equal batch length"
    );
    assert!(
        catalog_receipt.revision >= 1,
        "commit_catalog_batch revision must be >= 1"
    );

    let epg_batch = vec![
        EpgEntry {
            channel_id: "chan-1".to_owned(),
            title: "Morning Brief".to_owned(),
            start_epoch_sec: 1_700_000_000,
            end_epoch_sec: 1_700_003_600,
            description: Some("Daily headlines".to_owned()),
        },
        EpgEntry {
            channel_id: "chan-1".to_owned(),
            title: "Midday Update".to_owned(),
            start_epoch_sec: 1_700_003_600,
            end_epoch_sec: 1_700_007_200,
            description: None,
        },
    ];
    let epg_expected_len = epg_batch.len();

    let epg_receipt = catalog
        .commit_epg_batch(&provider, "2026-01-01", epg_batch, freshness)
        .expect("commit_epg_batch must succeed for a valid non-empty batch");
    assert_eq!(
        epg_receipt.applied_count, epg_expected_len,
        "commit_epg_batch applied_count must equal batch length"
    );
    assert!(
        epg_receipt.revision > catalog_receipt.revision,
        "commit_epg_batch revision ({}) must strictly exceed prior catalog revision ({})",
        epg_receipt.revision,
        catalog_receipt.revision
    );
}

/// Verifies persisted watch progress and preferred audio device invariants against a [UserStatePort].
///
/// Panics on any contract violation.
pub fn verify_user_state_progress_and_audio_pref<U: UserStatePort>(user_state: &U) {
    let missing = user_state
        .get_watch_progress("nonexistent-media-id")
        .expect("get_watch_progress must succeed for missing media_id");
    assert_eq!(
        missing, None,
        "get_watch_progress must return None for nonexistent media_id"
    );

    let initial = WatchProgress {
        media_id: "movie-42".to_owned(),
        position_sec: 120,
        duration_sec: Some(3_600),
        updated_at_epoch_sec: 1_700_000_100,
    };
    user_state
        .upsert_watch_progress(initial.clone(), true)
        .expect("upsert_watch_progress must succeed");

    let fetched_initial = user_state
        .get_watch_progress(&initial.media_id)
        .expect("get_watch_progress must succeed after upsert");
    assert_eq!(
        fetched_initial,
        Some(initial.clone()),
        "watch progress must round-trip after upsert with flush = true"
    );

    let updated = WatchProgress {
        media_id: initial.media_id.clone(),
        position_sec: 950,
        duration_sec: Some(3_600),
        updated_at_epoch_sec: 1_700_000_900,
    };
    user_state
        .upsert_watch_progress(updated.clone(), true)
        .expect("updating watch progress must succeed");

    let fetched_updated = user_state
        .get_watch_progress(&updated.media_id)
        .expect("get_watch_progress must succeed after update");
    assert_eq!(
        fetched_updated,
        Some(updated),
        "updating watch progress for the same media_id must overwrite the stored entry"
    );

    let device = DeviceId("hdmi:0".to_owned());
    user_state
        .set_preferred_audio_device(Some(device.clone()))
        .expect("set_preferred_audio_device(Some) must succeed");
    let current_device = user_state
        .preferred_audio_device()
        .expect("preferred_audio_device must succeed after setting");
    assert_eq!(
        current_device,
        Some(device),
        "preferred_audio_device must round-trip Some(device_id)"
    );

    user_state
        .set_preferred_audio_device(None)
        .expect("set_preferred_audio_device(None) must succeed");
    let cleared_device = user_state
        .preferred_audio_device()
        .expect("preferred_audio_device must succeed after clearing");
    assert_eq!(
        cleared_device, None,
        "set_preferred_audio_device(None) must clear preference back to None"
    );
}

fn assert_secret_redacted(secret: &SecretValue, raw: &str) {
    let debug = format!("{secret:?}");
    assert!(
        debug.contains("[REDACTED]") && !debug.contains(raw),
        "SecretValue Debug output must redact raw value"
    );

    let json = serde_json::to_string(secret).expect("SecretValue serialization must succeed");
    assert!(
        json.contains("[REDACTED]") && !json.contains(raw),
        "SecretValue JSON output must redact raw value"
    );
}

/// Verifies scoped secret vault isolation, deletion, and [SecretValue] redaction.
///
/// Panics on any contract violation.
pub fn verify_secret_vault_redaction<V: ScopedSecretVault>(vault: &V) {
    const SCOPE_A: &str = "provider-alpha";
    const SCOPE_B: &str = "provider-beta";
    const KEY: &str = "api-token";
    const RAW: &str = "super-secret-value-12345";

    let secret = SecretValue::new(RAW);
    assert_secret_redacted(&secret, RAW);

    vault
        .put_secret(SCOPE_A, KEY, secret)
        .expect("put_secret must succeed");

    let fetched = vault
        .get_secret(SCOPE_A, KEY)
        .expect("get_secret must succeed for scope A")
        .expect("stored secret must be present in scope A");
    assert_eq!(
        fetched.expose(),
        RAW,
        "retrieved secret expose() value must match stored secret"
    );
    assert_secret_redacted(&fetched, RAW);

    let cross_scope = vault
        .get_secret(SCOPE_B, KEY)
        .expect("get_secret must succeed for scope B");
    assert_eq!(
        cross_scope, None,
        "get_secret in another scope must return None (no cross-scope leakage)"
    );

    vault
        .delete_secret(SCOPE_A, KEY)
        .expect("delete_secret must succeed");
    let after_delete = vault
        .get_secret(SCOPE_A, KEY)
        .expect("get_secret must succeed after delete");
    assert_eq!(
        after_delete, None,
        "get_secret must return None after delete_secret"
    );
}

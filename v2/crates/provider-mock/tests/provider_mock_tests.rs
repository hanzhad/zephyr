//! Acceptance tests for `provider-mock` (`MockProvider`).
//!
//! Expected crate dependencies in `v2/crates/provider-mock/Cargo.toml`:
//! - `contracts = { path = "../contracts" }`
//! - `http-port = { path = "../http-port", features = ["fake"] }`
//!
//! Expected public API in `provider_mock`:
//! - `pub struct MockProvider`
//!   - `pub fn default_fixture() -> Self`
//!   - `pub fn with_transport(transport: http_port::fake::FakeHttpTransport) -> Self`
//! - `impl contracts::provider::MediaProvider for MockProvider`
//!
//! Fixture invariants:
//! - Deterministic across repeated `fetch_catalog("all")` and `fetch_epg(...)` calls.
//! - `capabilities()` reports `supports_live`, `supports_vod`, and `supports_epg` as `true`.
//! - Catalog contains at least one `MediaKind::LiveChannel`, at least one `MediaKind::Movie`,
//!   at least one playable non-DRM item (`DrmScheme::None`), and at least one Widevine item
//!   (`DrmScheme::Widevine`).
//! - `resolve_stream` returns `Ok(ResolvedStream)` for non-DRM items,
//!   `Err(ProviderError::DrmUnsupported { scheme: DrmScheme::Widevine })` for Widevine items,
//!   and `Err(ProviderError::NotFound { .. })` for unknown IDs.
//! - `fetch_epg` returns non-empty deterministic entries with `start_epoch_sec < end_epoch_sec`
//!   for a valid live channel, and `Err(ProviderError::NotFound { .. })` for an unknown channel.
//! - All tests are offline and deterministic.

use contracts::provider::{DrmScheme, MediaItem, MediaKind, MediaProvider, ProviderError};
use http_port::fake::FakeHttpTransport;
use provider_mock::MockProvider;

fn fetch_all_items(provider: &MockProvider) -> Vec<MediaItem> {
    let items = provider
        .fetch_catalog("all")
        .expect("default mock catalog fetch should succeed");
    assert!(!items.is_empty(), "catalog must not be empty");
    items
}

#[test]
fn default_fixture_exposes_valid_identity_and_capabilities() {
    let provider = MockProvider::default_fixture();
    let id = provider.provider_id();
    assert!(!id.0.trim().is_empty(), "provider_id must not be empty");

    let caps = provider.capabilities();
    assert!(caps.supports_live, "mock provider should support live");
    assert!(caps.supports_vod, "mock provider should support VOD");
    assert!(caps.supports_epg, "mock provider should support EPG");
    assert!(
        caps.supported_drm.contains(&DrmScheme::None),
        "mock provider should support non-DRM playback"
    );
    for host in &caps.allowed_asset_hosts {
        assert!(!host.trim().is_empty(), "allowed asset host must not be empty");
    }
}

#[test]
fn default_fixture_catalog_is_deterministic_and_covers_required_kinds() {
    let provider = MockProvider::default_fixture();
    let first = fetch_all_items(&provider);
    let second = fetch_all_items(&provider);
    assert_eq!(first, second, "fetch_catalog must be deterministic");

    assert!(
        first.iter().any(|item| item.kind == MediaKind::LiveChannel),
        "catalog must contain at least one LiveChannel"
    );
    assert!(
        first.iter().any(|item| item.kind == MediaKind::Movie),
        "catalog must contain at least one Movie"
    );
    assert!(
        first.iter().any(|item| item.drm_scheme == DrmScheme::None),
        "catalog must contain at least one non-DRM playable item"
    );
    assert!(
        first
            .iter()
            .any(|item| item.drm_scheme == DrmScheme::Widevine),
        "catalog must contain at least one Widevine item"
    );

    let provider_id = provider.provider_id();
    for item in &first {
        assert!(!item.id.trim().is_empty(), "item id must not be empty");
        assert!(!item.title.trim().is_empty(), "item title must not be empty");
        assert_eq!(
            &item.provider, provider_id,
            "item provider must match MockProvider::provider_id"
        );
    }
}

#[test]
fn fetch_epg_returns_deterministic_bounded_entries_for_live_channel() {
    let provider = MockProvider::default_fixture();
    let items = fetch_all_items(&provider);
    let live = items
        .iter()
        .find(|item| item.kind == MediaKind::LiveChannel)
        .expect("expected a live channel in default fixture");

    let first = provider
        .fetch_epg(&live.id, "2026-01-01")
        .expect("fetch_epg should succeed for live channel");
    let second = provider
        .fetch_epg(&live.id, "2026-01-01")
        .expect("fetch_epg should be repeatable");

    assert_eq!(first, second, "fetch_epg must be deterministic");
    assert!(!first.is_empty(), "EPG entries must not be empty");
    for entry in &first {
        assert_eq!(entry.channel_id, live.id);
        assert!(!entry.title.trim().is_empty());
        assert!(
            entry.start_epoch_sec < entry.end_epoch_sec,
            "EPG entry must satisfy start_epoch_sec < end_epoch_sec"
        );
    }
}

#[test]
fn fetch_epg_returns_not_found_for_unknown_channel() {
    let provider = MockProvider::default_fixture();
    let err = provider
        .fetch_epg("nonexistent-channel-id", "2026-01-01")
        .expect_err("unknown channel should fail with NotFound");
    assert!(
        matches!(err, ProviderError::NotFound { .. }),
        "expected ProviderError::NotFound, got {err:?}"
    );
}

#[test]
fn resolve_stream_returns_playable_stream_for_non_drm_item() {
    let provider = MockProvider::default_fixture();
    let items = fetch_all_items(&provider);
    let playable = items
        .iter()
        .find(|item| item.drm_scheme == DrmScheme::None)
        .expect("expected at least one non-DRM item");

    let stream = provider
        .resolve_stream(&playable.id)
        .expect("non-DRM stream resolution should succeed");
    assert_eq!(stream.media_id, playable.id);
    assert!(!stream.uri.trim().is_empty(), "stream uri must not be empty");
    assert_eq!(stream.drm_scheme, DrmScheme::None);
    assert_eq!(stream.is_live, playable.kind == MediaKind::LiveChannel);
}

#[test]
fn resolve_stream_rejects_widevine_item_with_drm_unsupported() {
    let provider = MockProvider::default_fixture();
    let items = fetch_all_items(&provider);
    let widevine = items
        .iter()
        .find(|item| item.drm_scheme == DrmScheme::Widevine)
        .expect("expected at least one Widevine item");

    let err = provider
        .resolve_stream(&widevine.id)
        .expect_err("Widevine item must be rejected");
    assert_eq!(
        err,
        ProviderError::DrmUnsupported {
            scheme: DrmScheme::Widevine
        }
    );
}

#[test]
fn resolve_stream_returns_not_found_for_unknown_id() {
    let provider = MockProvider::default_fixture();
    let err = provider
        .resolve_stream("nonexistent-media-id")
        .expect_err("unknown media id should fail with NotFound");
    assert!(
        matches!(err, ProviderError::NotFound { .. }),
        "expected ProviderError::NotFound, got {err:?}"
    );
}

#[test]
fn with_transport_accepts_fake_http_transport_and_serves_fixture() {
    let transport = FakeHttpTransport::new();
    let provider = MockProvider::with_transport(transport);

    assert!(!provider.provider_id().0.trim().is_empty());
    let items = fetch_all_items(&provider);
    assert!(items.iter().any(|item| item.kind == MediaKind::LiveChannel));
    assert!(items.iter().any(|item| item.kind == MediaKind::Movie));

    let playable = items
        .iter()
        .find(|item| item.drm_scheme == DrmScheme::None)
        .expect("expected non-DRM item");
    let stream = provider
        .resolve_stream(&playable.id)
        .expect("resolve_stream should work with FakeHttpTransport");
    assert_eq!(stream.media_id, playable.id);
    assert_eq!(stream.drm_scheme, DrmScheme::None);
}

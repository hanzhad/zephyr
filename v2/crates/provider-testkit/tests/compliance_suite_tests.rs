//! Acceptance tests for `provider-testkit` (`run_provider_compliance_suite`).
//!
//! Expected crate dependencies in `v2/crates/provider-testkit/Cargo.toml`:
//! - `contracts = { path = "../contracts" }`
//!
//! Expected public API in `provider_testkit`:
//! - `pub fn run_provider_compliance_suite<P: contracts::provider::MediaProvider>(provider: &P)`
//!
//! Compliance invariants verified by `run_provider_compliance_suite`:
//! - Non-empty `provider_id`.
//! - Valid `capabilities()` consistent with the returned catalog/EPG.
//! - Catalog item integrity (non-empty `id` and `title`, matching `provider`).
//! - EPG time bounds (`start_epoch_sec < end_epoch_sec`).
//! - Stream resolution succeeds for a valid non-DRM catalog item ID.
//! - `resolve_stream` returns `ProviderError::NotFound` for a nonexistent media ID.
//! - All tests are offline and deterministic.

use contracts::provider::{
    DrmScheme, EpgEntry, MediaItem, MediaKind, MediaProvider, ProviderCapabilities, ProviderError,
    ProviderId, ResolvedStream,
};
use provider_testkit::run_provider_compliance_suite;

struct StubProvider {
    id: ProviderId,
    caps: ProviderCapabilities,
    items: Vec<MediaItem>,
    epg: Vec<EpgEntry>,
    ignore_not_found: bool,
    fail_resolve: bool,
}

impl StubProvider {
    fn valid() -> Self {
        let id = ProviderId("stub-valid".to_string());
        Self {
            id: id.clone(),
            caps: ProviderCapabilities {
                supports_live: true,
                supports_vod: true,
                supports_epg: true,
                allowed_asset_hosts: vec!["assets.example.test".to_string()],
                supported_drm: vec![DrmScheme::None],
            },
            items: vec![
                MediaItem {
                    id: "live-1".to_string(),
                    provider: id.clone(),
                    kind: MediaKind::LiveChannel,
                    title: "News HD".to_string(),
                    category: Some("News".to_string()),
                    poster_asset: None,
                    duration_sec: None,
                    drm_scheme: DrmScheme::None,
                },
                MediaItem {
                    id: "movie-1".to_string(),
                    provider: id,
                    kind: MediaKind::Movie,
                    title: "Sample Film".to_string(),
                    category: Some("Drama".to_string()),
                    poster_asset: None,
                    duration_sec: Some(5400),
                    drm_scheme: DrmScheme::None,
                },
            ],
            epg: vec![EpgEntry {
                channel_id: "live-1".to_string(),
                title: "Morning Bulletin".to_string(),
                start_epoch_sec: 1_767_225_600,
                end_epoch_sec: 1_767_229_200,
                description: Some("Daily news update".to_string()),
            }],
            ignore_not_found: false,
            fail_resolve: false,
        }
    }
}

impl MediaProvider for StubProvider {
    fn provider_id(&self) -> &ProviderId {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.caps.clone()
    }

    fn fetch_catalog(&self, _scope: &str) -> Result<Vec<MediaItem>, ProviderError> {
        Ok(self.items.clone())
    }

    fn fetch_epg(&self, channel_id: &str, _day_utc: &str) -> Result<Vec<EpgEntry>, ProviderError> {
        let entries: Vec<EpgEntry> = self
            .epg
            .iter()
            .filter(|entry| entry.channel_id == channel_id)
            .cloned()
            .collect();
        if entries.is_empty() {
            Err(ProviderError::NotFound {
                resource: channel_id.to_string(),
            })
        } else {
            Ok(entries)
        }
    }

    fn resolve_stream(&self, media_id: &str) -> Result<ResolvedStream, ProviderError> {
        if self.fail_resolve {
            return Err(ProviderError::Network {
                message: "forced resolution failure".to_string(),
            });
        }
        if let Some(item) = self.items.iter().find(|item| item.id == media_id) {
            return Ok(ResolvedStream {
                media_id: item.id.clone(),
                uri: format!("https://stream.example.test/{}.m3u8", item.id),
                drm_scheme: item.drm_scheme,
                expires_at_epoch_sec: None,
                is_live: item.kind == MediaKind::LiveChannel,
            });
        }
        if self.ignore_not_found {
            return Ok(ResolvedStream {
                media_id: media_id.to_string(),
                uri: "https://stream.example.test/unexpected.m3u8".to_string(),
                drm_scheme: DrmScheme::None,
                expires_at_epoch_sec: None,
                is_live: false,
            });
        }
        Err(ProviderError::NotFound {
            resource: media_id.to_string(),
        })
    }
}

#[test]
fn compliance_suite_passes_for_valid_provider() {
    let provider = StubProvider::valid();
    run_provider_compliance_suite(&provider);
}

#[test]
#[should_panic]
fn compliance_suite_rejects_empty_provider_id() {
    let mut provider = StubProvider::valid();
    provider.id = ProviderId(String::new());
    run_provider_compliance_suite(&provider);
}

#[test]
#[should_panic]
fn compliance_suite_rejects_invalid_capabilities() {
    let mut provider = StubProvider::valid();
    provider.caps.supports_live = false;
    provider.caps.supports_vod = false;
    provider.caps.supports_epg = false;
    run_provider_compliance_suite(&provider);
}

#[test]
#[should_panic]
fn compliance_suite_rejects_catalog_item_with_empty_title() {
    let mut provider = StubProvider::valid();
    provider.items[0].title = String::new();
    run_provider_compliance_suite(&provider);
}

#[test]
#[should_panic]
fn compliance_suite_rejects_epg_with_inverted_time_bounds() {
    let mut provider = StubProvider::valid();
    provider.epg[0].start_epoch_sec = 200;
    provider.epg[0].end_epoch_sec = 100;
    run_provider_compliance_suite(&provider);
}

#[test]
#[should_panic]
fn compliance_suite_rejects_failed_stream_resolution_for_valid_id() {
    let mut provider = StubProvider::valid();
    provider.fail_resolve = true;
    run_provider_compliance_suite(&provider);
}

#[test]
#[should_panic]
fn compliance_suite_rejects_provider_missing_not_found_error() {
    let mut provider = StubProvider::valid();
    provider.ignore_not_found = true;
    run_provider_compliance_suite(&provider);
}

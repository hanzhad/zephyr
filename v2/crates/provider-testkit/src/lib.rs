//! Reusable compliance test harness for [`contracts::provider::MediaProvider`] implementations.

use contracts::provider::{DrmScheme, MediaKind, MediaProvider, ProviderError};

const COMPLIANCE_DAY_UTC: &str = "2026-01-01";
const MISSING_MEDIA_ID: &str = "__provider_testkit_nonexistent_id__";

/// Runs the core provider compliance invariants against `provider`, panicking on violation.
pub fn run_provider_compliance_suite<P: MediaProvider>(provider: &P) {
    let provider_id = provider.provider_id();
    assert!(
        !provider_id.0.trim().is_empty(),
        "provider_id must not be empty"
    );

    let caps = provider.capabilities();
    assert!(
        caps.supports_live || caps.supports_vod || caps.supports_epg,
        "provider must advertise at least one capability (live, vod, or epg)"
    );
    for host in &caps.allowed_asset_hosts {
        assert!(
            !host.trim().is_empty(),
            "allowed_asset_hosts entries must not be empty"
        );
    }

    let items = provider
        .fetch_catalog("all")
        .expect("fetch_catalog(\"all\") must succeed");
    assert!(!items.is_empty(), "catalog must not be empty");

    for item in &items {
        assert!(!item.id.trim().is_empty(), "catalog item id must not be empty");
        assert!(
            !item.title.trim().is_empty(),
            "catalog item title must not be empty"
        );
        assert_eq!(
            &item.provider, provider_id,
            "catalog item provider must match provider_id()"
        );
        if item.kind == MediaKind::LiveChannel {
            assert!(
                caps.supports_live,
                "provider returned LiveChannel without supports_live"
            );
        }
        if item.kind == MediaKind::Movie {
            assert!(
                caps.supports_vod,
                "provider returned Movie without supports_vod"
            );
        }
    }

    if caps.supports_epg {
        if let Some(live) = items.iter().find(|item| item.kind == MediaKind::LiveChannel) {
            let entries = provider
                .fetch_epg(&live.id, COMPLIANCE_DAY_UTC)
                .expect("fetch_epg must succeed for a valid live channel");
            assert!(!entries.is_empty(), "EPG entries must not be empty");
            for entry in &entries {
                assert_eq!(
                    entry.channel_id, live.id,
                    "EPG entry channel_id must match requested channel"
                );
                assert!(
                    !entry.title.trim().is_empty(),
                    "EPG entry title must not be empty"
                );
                assert!(
                    entry.start_epoch_sec < entry.end_epoch_sec,
                    "EPG entry must satisfy start_epoch_sec < end_epoch_sec"
                );
            }
        }
    }

    let playable = items
        .iter()
        .find(|item| item.drm_scheme == DrmScheme::None)
        .expect("catalog must contain at least one non-DRM playable item");
    let stream = provider
        .resolve_stream(&playable.id)
        .expect("resolve_stream must succeed for a valid non-DRM item");
    assert_eq!(
        stream.media_id, playable.id,
        "resolved stream media_id must match requested item id"
    );
    assert!(
        !stream.uri.trim().is_empty(),
        "resolved stream uri must not be empty"
    );
    assert_eq!(
        stream.drm_scheme,
        DrmScheme::None,
        "resolved stream drm_scheme must match non-DRM item"
    );
    assert_eq!(
        stream.is_live,
        playable.kind == MediaKind::LiveChannel,
        "resolved stream is_live must match item kind"
    );

    let err = provider
        .resolve_stream(MISSING_MEDIA_ID)
        .expect_err("resolve_stream must fail for a nonexistent media ID");
    assert!(
        matches!(err, ProviderError::NotFound { .. }),
        "expected ProviderError::NotFound for nonexistent media ID, got {err:?}"
    );
}

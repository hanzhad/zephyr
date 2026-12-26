//! Acceptance tests for pure stream URL expiry, redaction, and DRM guards.

use contracts::provider::{DrmScheme, ProviderError, ResolvedStream};
use provider_stream::{is_stream_expired, redact_stream_url, validate_drm_support};

fn sample_stream(expires_at_epoch_sec: Option<u64>, is_live: bool) -> ResolvedStream {
    ResolvedStream {
        media_id: "media-001".to_string(),
        uri: "https://cdn.example.com/live/channel.m3u8?quality=720p".to_string(),
        drm_scheme: DrmScheme::None,
        expires_at_epoch_sec,
        is_live,
    }
}

#[test]
fn validate_drm_support_allows_none_without_cdm() {
    assert_eq!(validate_drm_support(DrmScheme::None, &[]), Ok(()));
    assert_eq!(
        validate_drm_support(DrmScheme::None, &[DrmScheme::Widevine]),
        Ok(())
    );
}

#[test]
fn validate_drm_support_rejects_protected_schemes_without_cdm() {
    for scheme in [
        DrmScheme::Widevine,
        DrmScheme::PlayReady,
        DrmScheme::FairPlay,
    ] {
        assert_eq!(
            validate_drm_support(scheme, &[]),
            Err(ProviderError::DrmUnsupported { scheme })
        );
        assert_eq!(
            validate_drm_support(scheme, &[DrmScheme::None]),
            Err(ProviderError::DrmUnsupported { scheme })
        );
    }
}

#[test]
fn validate_drm_support_requires_exact_scheme_match() {
    let supported = [DrmScheme::Widevine];
    assert_eq!(validate_drm_support(DrmScheme::Widevine, &supported), Ok(()));
    assert_eq!(
        validate_drm_support(DrmScheme::PlayReady, &supported),
        Err(ProviderError::DrmUnsupported {
            scheme: DrmScheme::PlayReady
        })
    );
    assert_eq!(
        validate_drm_support(DrmScheme::FairPlay, &supported),
        Err(ProviderError::DrmUnsupported {
            scheme: DrmScheme::FairPlay
        })
    );
}

#[test]
fn is_stream_expired_never_expires_when_unset() {
    let stream = sample_stream(None, true);
    assert!(!is_stream_expired(&stream, 0, 0));
    assert!(!is_stream_expired(&stream, 1_700_000_000, 60));
    assert!(!is_stream_expired(&stream, u64::MAX, 300));
}

#[test]
fn is_stream_expired_honors_expiry_and_skew_window() {
    let vod = sample_stream(Some(1_100), false);
    assert!(!is_stream_expired(&vod, 1_000, 0));
    assert!(!is_stream_expired(&vod, 1_099, 0));
    assert!(is_stream_expired(&vod, 1_100, 0));
    assert!(is_stream_expired(&vod, 1_200, 0));

    let live = sample_stream(Some(1_050), true);
    assert!(!is_stream_expired(&live, 1_000, 49));
    assert!(is_stream_expired(&live, 1_000, 50));
    assert!(is_stream_expired(&live, 1_000, 60));
}

#[test]
fn is_stream_expired_saturates_without_overflow() {
    let stream = sample_stream(Some(100), false);
    assert!(is_stream_expired(&stream, u64::MAX, 60));

    let far_future = sample_stream(Some(u64::MAX), false);
    assert!(is_stream_expired(&far_future, u64::MAX - 5, 10));
}

#[test]
fn redact_stream_url_preserves_url_without_query() {
    let url = "https://cdn.example.com/vod/movie.m3u8";
    assert_eq!(redact_stream_url(url), url);
}

#[test]
fn redact_stream_url_scrubs_signature_and_token_params() {
    let url = "https://cdn.example.com/live/ch1.m3u8?quality=720p&sig=super-secret-sig&token=raw-session-val&fmt=hls";
    let redacted = redact_stream_url(url);

    assert_ne!(redacted, url);
    assert!(redacted.starts_with("https://cdn.example.com/live/ch1.m3u8?"));
    assert!(redacted.contains("quality=720p"));
    assert!(redacted.contains("fmt=hls"));
    assert!(!redacted.contains("super-secret-sig"));
    assert!(!redacted.contains("raw-session-val"));
}

#[test]
fn redact_stream_url_scrubs_sensitive_params_case_insensitively() {
    let url = "https://cdn.example.com/stream.mpd?Token=abc123&SIGNATURE=def456&X-Amz-Signature=ghi789&access_token=jkl012&auth=mno345&lang=en";
    let redacted = redact_stream_url(url);

    assert!(redacted.contains("lang=en"));
    for secret in ["abc123", "def456", "ghi789", "jkl012", "mno345"] {
        assert!(
            !redacted.contains(secret),
            "expected secret '{secret}' to be scrubbed from '{redacted}'"
        );
    }
}

#[test]
fn redact_stream_url_handles_fragment_without_leaking_query_secret() {
    let url = "https://cdn.example.com/live/ch2.m3u8?signature=frag-secret&quality=480p#t=30";
    let redacted = redact_stream_url(url);

    assert!(!redacted.contains("frag-secret"));
    assert!(redacted.contains("quality=480p"));
    assert!(redacted.ends_with("#t=30"));
}
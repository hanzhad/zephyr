//! Pure stream URL expiry, redaction, and DRM guard helpers.

use contracts::provider::{DrmScheme, ProviderError, ResolvedStream};

const REDACTED_VALUE: &str = "REDACTED";

const SENSITIVE_QUERY_KEYS: &[&str] = &[
    "access_token",
    "api_key",
    "apikey",
    "auth",
    "authorization",
    "hdnea",
    "hdnts",
    "hmac",
    "key",
    "secret",
    "session",
    "sig",
    "signature",
    "token",
    "x-amz-credential",
    "x-amz-security-token",
    "x-amz-signature",
    "x-goog-signature",
];

/// Validates that `scheme` is supported by the available CDM list.
///
/// [`DrmScheme::None`] is always permitted regardless of `supported`.
pub fn validate_drm_support(scheme: DrmScheme, supported: &[DrmScheme]) -> Result<(), ProviderError> {
    if scheme == DrmScheme::None || supported.contains(&scheme) {
        Ok(())
    } else {
        Err(ProviderError::DrmUnsupported { scheme })
    }
}

/// Returns `true` when `stream` has an expiration timestamp at or before
/// `now_epoch_sec + skew_sec` (using saturating addition).
pub fn is_stream_expired(stream: &ResolvedStream, now_epoch_sec: u64, skew_sec: u64) -> bool {
    match stream.expires_at_epoch_sec {
        None => false,
        Some(expires_at) => now_epoch_sec.saturating_add(skew_sec) >= expires_at,
    }
}

/// Redacts sensitive query parameter values (tokens, signatures, auth keys)
/// from a stream URL while preserving the path, safe query parameters, and fragment.
pub fn redact_stream_url(url: &str) -> String {
    let (without_fragment, fragment) = match url.split_once('#') {
        Some((before, frag)) => (before, Some(frag)),
        None => (url, None),
    };

    let (base, query) = match without_fragment.split_once('?') {
        Some((before, q)) => (before, q),
        None => return url.to_string(),
    };

    let mut out = String::with_capacity(url.len());
    out.push_str(base);
    out.push('?');

    for (idx, part) in query.split('&').enumerate() {
        if idx > 0 {
            out.push('&');
        }
        match part.split_once('=') {
            Some((key, _value)) if is_sensitive_query_key(key) => {
                out.push_str(key);
                out.push('=');
                out.push_str(REDACTED_VALUE);
            }
            _ => out.push_str(part),
        }
    }

    if let Some(frag) = fragment {
        out.push('#');
        out.push_str(frag);
    }

    out
}

fn is_sensitive_query_key(key: &str) -> bool {
    SENSITIVE_QUERY_KEYS
        .iter()
        .any(|candidate| key.eq_ignore_ascii_case(candidate))
}

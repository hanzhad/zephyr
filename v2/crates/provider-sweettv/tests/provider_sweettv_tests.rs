//! Acceptance tests for `provider-sweettv` (`SweetTvProvider`).
//!
//! Expected crate dependencies in `v2/crates/provider-sweettv/Cargo.toml`:
//! - `contracts = { path = "../contracts" }`
//! - `http-port = { path = "../http-port" }` (NO `reqwest` dependency; Law 3)
//! - `serde = { workspace = true }`
//! - `serde_json = { workspace = true }`
//!
//! Expected dev-dependencies:
//! - `http-port = { path = "../http-port", features = ["fake"] }`
//! - `provider-testkit = { path = "../provider-testkit" }`
//!
//! Expected public API in `provider_sweettv`:
//! - `pub const PROVIDER_ID: &str = "sweettv";`
//! - `pub struct SweetTvProvider<T: http_port::HttpTransport>`
//!   - `pub fn new(http: http_port::HostScopedHttp<T>, base_url: impl Into<String>) -> Self`
//! - `impl<T: http_port::HttpTransport> contracts::provider::MediaProvider for SweetTvProvider<T>`
//!
//! Expected wire contract over `HostScopedHttp<T>`:
//! - `GET {base_url}/v1/catalog?scope={scope}`
//!   JSON: `{ "items": [{ "id", "kind", "title", "category", "duration_sec", "drm_scheme" }] }`
//!   where `kind` is `"live_channel" | "movie" | "series" | "episode"` and
//!   `drm_scheme` is `"none" | "widevine" | "playready" | "fairplay"`.
//! - `GET {base_url}/v1/epg?channel_id={channel_id}&day={day_utc}`
//!   JSON: `{ "entries": [{ "channel_id", "title", "start_epoch_sec", "end_epoch_sec", "description" }] }`
//! - `GET {base_url}/v1/stream/{media_id}`
//!   JSON: `{ "media_id", "uri", "drm_scheme", "expires_at_epoch_sec", "is_live" }`
//!   If `drm_scheme != "none"`, `resolve_stream` MUST return
//!   `Err(ProviderError::DrmUnsupported { scheme })` immediately without retrying or hanging.
//!
//! Expected HTTP error mapping:
//! - `401` / `403` -> `ProviderError::AuthRequired { provider: ProviderId("sweettv") }`
//! - `404` -> `ProviderError::NotFound { resource }`
//! - `429` -> `ProviderError::RateLimited { retry_after_sec }` (parses `Retry-After` header if numeric)
//! - `5xx`, invalid JSON, or `HttpError` (including `HostDenied` / `SsrfBlocked`)
//!   -> `ProviderError::Network { message }`
//!
//! All tests are strictly offline using `http_port::fake::FakeHttpTransport`.

use contracts::provider::{DrmScheme, MediaKind, MediaProvider, ProviderError, ProviderId};
use http_port::fake::FakeHttpTransport;
use http_port::{HostPolicy, HostScopedHttp, HttpMethod, HttpResponse};
use provider_sweettv::SweetTvProvider;

const DEFAULT_BASE_URL: &str = "https://api.sweet.tv";
const ALLOWED_HOSTS: &[&str] = &["api.sweet.tv", "*.sweet.tv"];

const CATALOG_JSON: &str = r#"{
  "items": [
    {
      "id": "stv-live-1",
      "kind": "live_channel",
      "title": "UA News HD",
      "category": "News",
      "duration_sec": null,
      "drm_scheme": "none"
    },
    {
      "id": "stv-live-drm",
      "kind": "live_channel",
      "title": "Protected Sports",
      "category": "Sports",
      "duration_sec": null,
      "drm_scheme": "widevine"
    },
    {
      "id": "stv-movie-1",
      "kind": "movie",
      "title": "Carpathian Horizon",
      "category": "Documentary",
      "duration_sec": 5400,
      "drm_scheme": "none"
    }
  ]
}"#;

const EPG_JSON: &str = r#"{
  "entries": [
    {
      "channel_id": "stv-live-1",
      "title": "Morning Edition",
      "start_epoch_sec": 1767225600,
      "end_epoch_sec": 1767229200,
      "description": "Hourly news and weather."
    },
    {
      "channel_id": "stv-live-1",
      "title": "Midday Report",
      "start_epoch_sec": 1767229200,
      "end_epoch_sec": 1767232800,
      "description": "Regional and world headlines."
    }
  ]
}"#;

const STREAM_LIVE_OK_JSON: &str = r#"{
  "media_id": "stv-live-1",
  "uri": "https://stream.sweet.tv/hls/stv-live-1.m3u8",
  "drm_scheme": "none",
  "expires_at_epoch_sec": 1767312000,
  "is_live": true
}"#;

fn make_provider(
    transport: FakeHttpTransport,
    base_url: &str,
) -> SweetTvProvider<FakeHttpTransport> {
    let policy = HostPolicy::from_allowed_hosts(ALLOWED_HOSTS.iter().copied());
    let http = HostScopedHttp::new(transport, policy);
    SweetTvProvider::new(http, base_url)
}

fn json_response(status: u16, body: &str) -> HttpResponse {
    let mut response = HttpResponse::new(status, body.as_bytes().to_vec());
    response
        .headers
        .push(("Content-Type".to_string(), "application/json".to_string()));
    response
}

fn stub_happy_path(transport: &FakeHttpTransport) {
    transport.stub_matching(
        HttpMethod::Get,
        "/v1/catalog",
        Ok(json_response(200, CATALOG_JSON)),
    );
    transport.stub_matching(
        HttpMethod::Get,
        "/v1/epg",
        Ok(json_response(200, EPG_JSON)),
    );
    transport.stub_matching(
        HttpMethod::Get,
        "/v1/stream/stv-live-1",
        Ok(json_response(200, STREAM_LIVE_OK_JSON)),
    );
    transport.stub_matching(
        HttpMethod::Get,
        "/v1/stream/__provider_testkit_nonexistent_id__",
        Ok(json_response(404, r#"{"error":"not_found"}"#)),
    );
}

#[test]
fn passes_provider_testkit_compliance_suite_offline() {
    let transport = FakeHttpTransport::new();
    stub_happy_path(&transport);
    let provider = make_provider(transport, DEFAULT_BASE_URL);

    provider_testkit::run_provider_compliance_suite(&provider);
}

#[test]
fn exposes_sweettv_identity_and_capabilities() {
    let transport = FakeHttpTransport::new();
    let provider = make_provider(transport, DEFAULT_BASE_URL);

    assert_eq!(provider.provider_id(), &ProviderId("sweettv".to_string()));

    let caps = provider.capabilities();
    assert!(caps.supports_live, "sweettv must support live channels");
    assert!(caps.supports_vod, "sweettv must support VOD");
    assert!(caps.supports_epg, "sweettv must support EPG");
    assert!(
        caps.supported_drm.contains(&DrmScheme::None),
        "sweettv must support non-DRM streams"
    );
    assert!(
        !caps.allowed_asset_hosts.is_empty(),
        "sweettv must advertise allowed asset hosts"
    );
    assert!(
        caps.allowed_asset_hosts.iter().all(|h| !h.trim().is_empty()),
        "allowed_asset_hosts must not contain empty entries"
    );
}

#[test]
fn catalog_and_stream_resolution_use_injected_http_transport() {
    let transport = FakeHttpTransport::new();
    stub_happy_path(&transport);
    let provider = make_provider(transport.clone(), DEFAULT_BASE_URL);

    let items = provider
        .fetch_catalog("all")
        .expect("catalog fetch should succeed");
    assert_eq!(items.len(), 3);
    assert!(items.iter().any(|i| i.kind == MediaKind::LiveChannel));
    assert!(items.iter().any(|i| i.kind == MediaKind::Movie));

    let stream = provider
        .resolve_stream("stv-live-1")
        .expect("non-DRM stream resolution should succeed");
    assert_eq!(stream.media_id, "stv-live-1");
    assert_eq!(stream.drm_scheme, DrmScheme::None);
    assert!(stream.is_live);
    assert_eq!(stream.expires_at_epoch_sec, Some(1_767_312_000));
    assert!(stream.uri.starts_with("https://stream.sweet.tv/"));

    let recorded = transport.recorded();
    assert_eq!(
        recorded.len(),
        2,
        "expected exactly one catalog request and one stream request"
    );
    assert!(recorded[0].url.contains("/v1/catalog"));
    assert!(recorded[1].url.contains("/v1/stream/stv-live-1"));
}

#[test]
fn fetch_epg_returns_bounded_entries_for_channel() {
    let transport = FakeHttpTransport::new();
    stub_happy_path(&transport);
    let provider = make_provider(transport.clone(), DEFAULT_BASE_URL);

    let entries = provider
        .fetch_epg("stv-live-1", "2026-01-01")
        .expect("EPG fetch should succeed");
    assert_eq!(entries.len(), 2);
    for entry in &entries {
        assert_eq!(entry.channel_id, "stv-live-1");
        assert!(entry.start_epoch_sec < entry.end_epoch_sec);
    }

    let recorded = transport.recorded();
    assert_eq!(recorded.len(), 1);
    assert!(recorded[0].url.contains("/v1/epg"));
    assert!(recorded[0].url.contains("stv-live-1"));
    assert!(recorded[0].url.contains("2026-01-01"));
}

#[test]
fn drm_protected_stream_returns_drm_unsupported_without_retrying() {
    let transport = FakeHttpTransport::new();
    transport.stub_matching(
        HttpMethod::Get,
        "/v1/stream/stv-drm-widevine",
        Ok(json_response(
            200,
            r#"{
              "media_id": "stv-drm-widevine",
              "uri": "https://stream.sweet.tv/dash/stv-drm-widevine.mpd",
              "drm_scheme": "widevine",
              "expires_at_epoch_sec": 1767312000,
              "is_live": false
            }"#,
        )),
    );
    let provider = make_provider(transport.clone(), DEFAULT_BASE_URL);

    let err = provider
        .resolve_stream("stv-drm-widevine")
        .expect_err("DRM-protected stream must fail cleanly");
    assert_eq!(
        err,
        ProviderError::DrmUnsupported {
            scheme: DrmScheme::Widevine
        }
    );
    assert_eq!(
        transport.request_count(),
        1,
        "DRM rejection must not trigger retries or follow-up requests"
    );
}

#[test]
fn playready_and_fairplay_streams_return_drm_unsupported() {
    for (media_id, scheme_wire, expected_scheme) in [
        ("stv-pr", "playready", DrmScheme::PlayReady),
        ("stv-fp", "fairplay", DrmScheme::FairPlay),
    ] {
        let transport = FakeHttpTransport::new();
        transport.stub_matching(
            HttpMethod::Get,
            format!("/v1/stream/{media_id}"),
            Ok(json_response(
                200,
                &format!(
                    r#"{{"media_id":"{media_id}","uri":"https://stream.sweet.tv/{media_id}.mpd","drm_scheme":"{scheme_wire}","expires_at_epoch_sec":null,"is_live":false}}"#
                ),
            )),
        );
        let provider = make_provider(transport.clone(), DEFAULT_BASE_URL);

        let err = provider
            .resolve_stream(media_id)
            .expect_err("protected stream must return DrmUnsupported");
        assert_eq!(
            err,
            ProviderError::DrmUnsupported {
                scheme: expected_scheme
            }
        );
        assert_eq!(transport.request_count(), 1);
    }
}

#[test]
fn http_401_and_403_map_to_auth_required() {
    for status in [401_u16, 403_u16] {
        let transport = FakeHttpTransport::new();
        transport.stub_matching(
            HttpMethod::Get,
            "/v1/catalog",
            Ok(json_response(status, r#"{"error":"unauthorized"}"#)),
        );
        let provider = make_provider(transport, DEFAULT_BASE_URL);

        let err = provider
            .fetch_catalog("all")
            .expect_err("401/403 must map to AuthRequired");
        assert_eq!(
            err,
            ProviderError::AuthRequired {
                provider: ProviderId("sweettv".to_string())
            }
        );
    }
}

#[test]
fn http_404_maps_to_not_found() {
    let transport = FakeHttpTransport::new();
    transport.stub_matching(
        HttpMethod::Get,
        "/v1/stream/missing-id",
        Ok(json_response(404, r#"{"error":"not_found"}"#)),
    );
    let provider = make_provider(transport, DEFAULT_BASE_URL);

    let err = provider
        .resolve_stream("missing-id")
        .expect_err("404 must map to NotFound");
    assert!(
        matches!(err, ProviderError::NotFound { .. }),
        "expected ProviderError::NotFound, got {err:?}"
    );
}

#[test]
fn http_429_maps_to_rate_limited_with_optional_retry_after() {
    let transport_with_header = FakeHttpTransport::new();
    let mut limited = json_response(429, r#"{"error":"rate_limited"}"#);
    limited
        .headers
        .push(("Retry-After".to_string(), "42".to_string()));
    transport_with_header.stub_matching(HttpMethod::Get, "/v1/catalog", Ok(limited));
    let provider_with_header = make_provider(transport_with_header, DEFAULT_BASE_URL);

    let err = provider_with_header
        .fetch_catalog("all")
        .expect_err("429 must map to RateLimited");
    assert_eq!(
        err,
        ProviderError::RateLimited {
            retry_after_sec: Some(42)
        }
    );

    let transport_no_header = FakeHttpTransport::new();
    transport_no_header.stub_matching(
        HttpMethod::Get,
        "/v1/catalog",
        Ok(json_response(429, r#"{"error":"rate_limited"}"#)),
    );
    let provider_no_header = make_provider(transport_no_header, DEFAULT_BASE_URL);

    let err = provider_no_header
        .fetch_catalog("all")
        .expect_err("429 without Retry-After must map to RateLimited");
    assert_eq!(
        err,
        ProviderError::RateLimited {
            retry_after_sec: None
        }
    );
}

#[test]
fn http_500_and_malformed_json_map_to_network_error() {
    let transport_500 = FakeHttpTransport::new();
    transport_500.stub_matching(
        HttpMethod::Get,
        "/v1/catalog",
        Ok(json_response(500, r#"{"error":"internal"}"#)),
    );
    let provider_500 = make_provider(transport_500, DEFAULT_BASE_URL);

    let err_500 = provider_500
        .fetch_catalog("all")
        .expect_err("500 must map to Network error");
    assert!(
        matches!(err_500, ProviderError::Network { .. }),
        "expected ProviderError::Network for 500, got {err_500:?}"
    );

    let transport_bad_json = FakeHttpTransport::new();
    transport_bad_json.stub_matching(
        HttpMethod::Get,
        "/v1/catalog",
        Ok(json_response(200, "{not valid json")),
    );
    let provider_bad_json = make_provider(transport_bad_json, DEFAULT_BASE_URL);

    let err_bad_json = provider_bad_json
        .fetch_catalog("all")
        .expect_err("malformed JSON must map to Network error");
    assert!(
        matches!(err_bad_json, ProviderError::Network { .. }),
        "expected ProviderError::Network for invalid JSON, got {err_bad_json:?}"
    );
}

#[test]
fn host_scoped_http_blocks_disallowed_and_ssrf_hosts_before_transport() {
    let transport = FakeHttpTransport::new();
    let provider = make_provider(transport.clone(), "https://evil.example.com");

    let catalog_err = provider
        .fetch_catalog("all")
        .expect_err("disallowed host must be blocked by HostScopedHttp");
    assert!(
        matches!(catalog_err, ProviderError::Network { .. }),
        "expected ProviderError::Network for disallowed host, got {catalog_err:?}"
    );
    assert_eq!(
        transport.request_count(),
        0,
        "disallowed host must never reach inner FakeHttpTransport"
    );

    let stream_err = provider
        .resolve_stream("stv-live-1")
        .expect_err("disallowed host must be blocked for resolve_stream");
    assert!(matches!(stream_err, ProviderError::Network { .. }));
    assert_eq!(
        transport.request_count(),
        0,
        "disallowed host must never reach inner FakeHttpTransport"
    );

    let ssrf_transport = FakeHttpTransport::new();
    let ssrf_provider = make_provider(
        ssrf_transport.clone(),
        "https://evil.example.com\\.api.sweet.tv",
    );
    let ssrf_err = ssrf_provider
        .fetch_catalog("all")
        .expect_err("SSRF host-confusion URL must be blocked");
    assert!(matches!(ssrf_err, ProviderError::Network { .. }));
    assert_eq!(
        ssrf_transport.request_count(),
        0,
        "SSRF URL must never reach inner FakeHttpTransport"
    );
}

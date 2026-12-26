//! Contract-test harness crate linking `provider-mock`, `provider-testkit`, and `http-port`.

use contracts::provider::{DrmScheme, MediaProvider, ProviderError};
use http_port::fake::FakeHttpTransport;
use http_port::{
    HostPolicy, HostScopedHttp, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport,
};
use provider_mock::MockProvider;
use provider_testkit::run_provider_compliance_suite;

const DRM_PROTECTED_MEDIA_ID: &str = "mock-movie-2";

/// Constructs a [`MockProvider`] and runs the full provider compliance suite against it.
pub fn verify_mock_provider_compliance() {
    let provider = MockProvider::default_fixture();
    run_provider_compliance_suite(&provider);
}

/// Verifies that resolving a Widevine-protected mock item fails with [`ProviderError::DrmUnsupported`].
pub fn verify_drm_unsupported_rejection() {
    let provider = MockProvider::default_fixture();
    let err = provider
        .resolve_stream(DRM_PROTECTED_MEDIA_ID)
        .expect_err("resolve_stream must reject Widevine-protected media");
    assert_eq!(
        err,
        ProviderError::DrmUnsupported {
            scheme: DrmScheme::Widevine,
        },
        "expected DrmUnsupported(Widevine) for {DRM_PROTECTED_MEDIA_ID}, got {err:?}"
    );
}

/// Verifies that [`HostScopedHttp`] over [`FakeHttpTransport`] allows configured provider hosts
/// and blocks disallowed and host-confusion/SSRF URLs before reaching the inner transport.
pub fn verify_host_scoped_fake_http() {
    let provider = MockProvider::default_fixture();
    let allowed_hosts = provider.capabilities().allowed_asset_hosts;
    assert!(
        !allowed_hosts.is_empty(),
        "provider must declare at least one allowed asset host"
    );
    let allowed_host = allowed_hosts[0].clone();

    let fake = FakeHttpTransport::new();
    fake.push_response(Ok(HttpResponse::new(200, b"ok".to_vec())));

    let policy = HostPolicy::from_allowed_hosts(allowed_hosts);
    let client = HostScopedHttp::new(fake, policy);

    let allowed_url = format!("https://{allowed_host}/poster.png");
    let response = client
        .send(HttpRequest::new(HttpMethod::Get, allowed_url))
        .expect("request to allowed provider host must succeed");
    assert_eq!(response.status, 200, "expected 200 OK from fake transport");
    assert_eq!(
        client.inner().request_count(),
        1,
        "allowed request must reach FakeHttpTransport"
    );

    let disallowed_err = client
        .send(HttpRequest::new(
            HttpMethod::Get,
            "https://disallowed.example.invalid/poster.png",
        ))
        .expect_err("request to disallowed host must be rejected");
    assert!(
        matches!(disallowed_err, HttpError::HostDenied { .. }),
        "expected HostDenied for disallowed host, got {disallowed_err:?}"
    );
    assert_eq!(
        client.inner().request_count(),
        1,
        "disallowed host request must not reach FakeHttpTransport"
    );

    let ssrf_urls = [
        format!("https://evil.example@{allowed_host}/poster.png"),
        format!("https://evil.example\\.{allowed_host}/poster.png"),
        format!("https://evil.example%2f.{allowed_host}/poster.png"),
        format!("https://evil.example\x00.{allowed_host}/poster.png"),
    ];
    for url in ssrf_urls {
        let err = client
            .send(HttpRequest::new(HttpMethod::Get, &url))
            .expect_err("SSRF/host-confusion URL must be blocked");
        assert!(
            matches!(err, HttpError::SsrfBlocked { .. }),
            "expected SsrfBlocked for {url:?}, got {err:?}"
        );
        assert_eq!(
            client.inner().request_count(),
            1,
            "SSRF-blocked request for {url:?} must not reach FakeHttpTransport"
        );
    }
}

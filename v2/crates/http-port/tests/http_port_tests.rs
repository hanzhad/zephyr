//! Acceptance tests for `http-port` (PR 0.3).
//!
//! Expected `v2/crates/http-port/Cargo.toml` feature:
//! ```toml
//! [features]
//! fake = []
//! ```
//!
//! Expected public API in `http_port` (zero `reqwest` dependency, sync `Send + Sync`):
//!
//! - `#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]`
//!   `pub enum HttpMethod { Get, Post, Put, Delete, Head }`
//!
//! - `#[derive(Clone, Debug, PartialEq, Eq)]`
//!   `pub struct HttpRequest { pub method: HttpMethod, pub url: String, pub headers: Vec<(String, String)>, pub body: Vec<u8> }`
//!   - `HttpRequest::new(method: HttpMethod, url: impl Into<String>) -> Self`
//!
//! - `#[derive(Clone, Debug, PartialEq, Eq)]`
//!   `pub struct HttpResponse { pub status: u16, pub headers: Vec<(String, String)>, pub body: Vec<u8> }`
//!   - `HttpResponse::new(status: u16, body: impl Into<Vec<u8>>) -> Self`
//!
//! - `#[derive(Clone, Debug, PartialEq, Eq)]` (implements `std::fmt::Display` + `std::error::Error`)
//!   `pub enum HttpError {`
//!   `    HostDenied { host: String },`
//!   `    SsrfBlocked { reason: String },`
//!   `    Timeout,`
//!   `    Cancelled,`
//!   `    Transport { message: String },`
//!   `}`
//!
//! - `pub trait HttpTransport: Send + Sync {`
//!   `    fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError>;`
//!   `}`
//!
//! - `#[derive(Clone, Debug, Default)]`
//!   `pub struct HostPolicy`
//!   - `HostPolicy::from_allowed_hosts<I, S>(rules: I) -> Self where I: IntoIterator<Item = S>, S: Into<String>`
//!     - Exact rule `"api.example.com"` matches only `api.example.com` (case-insensitive, port ignored).
//!     - Wildcard subdomain rule `"*.example.com"` matches `a.example.com` and `a.b.example.com`,
//!       but NOT `example.com` itself and NOT `evil-example.com`.
//!   - `HostPolicy::check_url(&self, url: &str) -> Result<String, HttpError>`
//!     - Returns normalized lowercase host on allow.
//!     - Returns `Err(HttpError::SsrfBlocked { reason })` for malformed URLs, non-`http`/`https` schemes
//!       (`file://`, `ftp://`, `javascript:`, etc.), or empty hosts.
//!     - Returns `Err(HttpError::HostDenied { host })` for valid `http`/`https` URLs whose host is not allowed.
//!   - `HostPolicy::allows_url(&self, url: &str) -> bool`
//!
//! - `pub struct HostScopedHttp<T: HttpTransport>` (implements `HttpTransport`)
//!   - `HostScopedHttp::new(inner: T, policy: HostPolicy) -> Self`
//!   - `HostScopedHttp::policy(&self) -> &HostPolicy`
//!   - `HostScopedHttp::inner(&self) -> &T`
//!   - Validates `request.url` against `HostPolicy::check_url` BEFORE calling `inner.send(request)`.
//!
//! - Feature-gated `#[cfg(feature = "fake")] pub mod fake`:
//!   - `#[derive(Clone, Default)] pub struct FakeHttpTransport` (implements `HttpTransport`, zero network I/O)
//!   - `FakeHttpTransport::new() -> Self`
//!   - `FakeHttpTransport::push_response(&self, result: Result<HttpResponse, HttpError>)` (FIFO queue)
//!   - `FakeHttpTransport::stub_matching(&self, method: HttpMethod, url_contains: impl Into<String>, result: Result<HttpResponse, HttpError>)`
//!   - `FakeHttpTransport::recorded(&self) -> Vec<HttpRequest>`
//!   - `FakeHttpTransport::request_count(&self) -> usize`

use std::sync::{Arc, Mutex};

use http_port::{HostPolicy, HostScopedHttp, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport};

#[derive(Clone, Default)]
struct RecordingTransport {
    recorded: Arc<Mutex<Vec<HttpRequest>>>,
}

impl RecordingTransport {
    fn recorded(&self) -> Vec<HttpRequest> {
        self.recorded.lock().expect("recording mutex").clone()
    }
}

impl HttpTransport for RecordingTransport {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        self.recorded.lock().expect("recording mutex").push(request);
        Ok(HttpResponse::new(200, b"ok".to_vec()))
    }
}

#[test]
fn http_types_and_errors_cover_all_variants_and_display() {
    let methods = [
        HttpMethod::Get,
        HttpMethod::Post,
        HttpMethod::Put,
        HttpMethod::Delete,
        HttpMethod::Head,
    ];
    assert_eq!(methods.len(), 5);
    assert_ne!(HttpMethod::Get, HttpMethod::Post);

    let req = HttpRequest::new(HttpMethod::Post, "https://api.example.com/v1/catalog");
    assert_eq!(req.method, HttpMethod::Post);
    assert_eq!(req.url, "https://api.example.com/v1/catalog");
    assert!(req.headers.is_empty());
    assert!(req.body.is_empty());

    let resp = HttpResponse::new(201, br#"{"ok":true}"#.to_vec());
    assert_eq!(resp.status, 201);
    assert!(resp.headers.is_empty());
    assert_eq!(resp.body, br#"{"ok":true}"#);

    let errors = [
        HttpError::HostDenied {
            host: "evil.example".into(),
        },
        HttpError::SsrfBlocked {
            reason: "disallowed scheme".into(),
        },
        HttpError::Timeout,
        HttpError::Cancelled,
        HttpError::Transport {
            message: "connection reset".into(),
        },
    ];
    for err in &errors {
        assert!(!err.to_string().trim().is_empty(), "Display must be non-empty for {err:?}");
    }
    assert!(matches!(
        &errors[0],
        HttpError::HostDenied { host } if host == "evil.example"
    ));
    assert!(matches!(
        &errors[1],
        HttpError::SsrfBlocked { reason } if reason.contains("scheme")
    ));
}

#[test]
fn host_policy_matches_exact_and_subdomain_rules_case_insensitively() {
    let policy = HostPolicy::from_allowed_hosts(["api.example.com", "*.cdn.example.net"]);

    assert_eq!(
        policy.check_url("https://api.example.com/v1/items"),
        Ok("api.example.com".into())
    );
    assert_eq!(
        policy.check_url("HTTP://API.EXAMPLE.COM:8080/health"),
        Ok("api.example.com".into())
    );
    assert_eq!(
        policy.check_url("https://img.cdn.example.net/poster.jpg"),
        Ok("img.cdn.example.net".into())
    );
    assert_eq!(
        policy.check_url("https://eu.edge.cdn.example.net/poster.jpg"),
        Ok("eu.edge.cdn.example.net".into())
    );
    assert!(policy.allows_url("https://api.example.com/"));
    assert!(policy.allows_url("https://img.cdn.example.net/"));
}

#[test]
fn host_policy_denies_unlisted_hosts_and_near_miss_suffixes() {
    let policy = HostPolicy::from_allowed_hosts(["api.example.com", "*.cdn.example.net"]);

    // Apex domain must not match a wildcard subdomain rule.
    assert_eq!(
        policy.check_url("https://cdn.example.net/file"),
        Err(HttpError::HostDenied {
            host: "cdn.example.net".into()
        })
    );
    // Near-miss suffix must not match.
    assert_eq!(
        policy.check_url("https://evil-cdn.example.net/file"),
        Err(HttpError::HostDenied {
            host: "evil-cdn.example.net".into()
        })
    );
    // Subdomain must not match an exact rule.
    assert_eq!(
        policy.check_url("https://sub.api.example.com/v1"),
        Err(HttpError::HostDenied {
            host: "sub.api.example.com".into()
        })
    );
    // Completely unlisted host.
    assert_eq!(
        policy.check_url("https://attacker.invalid/steal"),
        Err(HttpError::HostDenied {
            host: "attacker.invalid".into()
        })
    );
    assert!(!policy.allows_url("https://attacker.invalid/steal"));
}

#[test]
fn host_policy_blocks_malformed_and_non_http_schemes() {
    let policy = HostPolicy::from_allowed_hosts(["api.example.com", "*.example.com"]);

    let invalid_urls = [
        "file:///etc/passwd",
        "ftp://api.example.com/archive.tar",
        "javascript:alert(1)",
        "https:///missing-host",
        "http://:8080/empty-host",
        "not-a-url",
        "",
    ];

    for url in invalid_urls {
        let res = policy.check_url(url);
        assert!(
            matches!(res, Err(HttpError::SsrfBlocked { .. })),
            "expected SsrfBlocked for URL {url:?}, got {res:?}"
        );
        assert!(!policy.allows_url(url), "expected allows_url({url:?}) == false");
    }
}

#[test]
fn host_scoped_http_forwards_allowed_requests_verbatim() {
    let inner = RecordingTransport::default();
    let policy = HostPolicy::from_allowed_hosts(["api.example.com", "*.cdn.example.net"]);
    let scoped = HostScopedHttp::new(inner, policy);

    let req = HttpRequest {
        method: HttpMethod::Put,
        url: "https://api.example.com/v1/state".into(),
        headers: vec![("x-trace-id".into(), "trace-42".into())],
        body: b"payload".to_vec(),
    };

    let resp = scoped.send(req.clone()).expect("allowed request must succeed");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"ok");

    let recorded = scoped.inner().recorded();
    assert_eq!(recorded, vec![req]);
    assert!(scoped.policy().allows_url("https://api.example.com/"));
}

#[test]
fn host_scoped_http_rejects_disallowed_and_invalid_urls_before_transport() {
    let inner = RecordingTransport::default();
    let policy = HostPolicy::from_allowed_hosts(["api.example.com"]);
    let scoped = HostScopedHttp::new(inner, policy);

    let denied = scoped.send(HttpRequest::new(
        HttpMethod::Get,
        "https://evil.example/secret",
    ));
    assert_eq!(
        denied,
        Err(HttpError::HostDenied {
            host: "evil.example".into()
        })
    );

    let blocked = scoped.send(HttpRequest::new(HttpMethod::Get, "file:///etc/hosts"));
    assert!(matches!(blocked, Err(HttpError::SsrfBlocked { .. })));

    assert_eq!(
        scoped.inner().recorded().len(),
        0,
        "underlying transport must receive 0 requests when HostPolicy rejects"
    );
}

#[cfg(feature = "fake")]
mod fake_transport_tests {
    use http_port::fake::FakeHttpTransport;
    use http_port::{
        HostPolicy, HostScopedHttp, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport,
    };

    #[test]
    fn fake_transport_serves_fifo_scripted_responses_and_records_requests() {
        let fake = FakeHttpTransport::new();
        fake.push_response(Ok(HttpResponse::new(200, b"first".to_vec())));
        fake.push_response(Err(HttpError::Timeout));

        let r1 = fake
            .send(HttpRequest::new(HttpMethod::Get, "https://api.example.com/1"))
            .expect("first scripted response");
        assert_eq!(r1.status, 200);
        assert_eq!(r1.body, b"first");

        let r2 = fake.send(HttpRequest::new(
            HttpMethod::Delete,
            "https://api.example.com/2",
        ));
        assert_eq!(r2, Err(HttpError::Timeout));

        assert_eq!(fake.request_count(), 2);
        let recorded = fake.recorded();
        assert_eq!(recorded[0].method, HttpMethod::Get);
        assert_eq!(recorded[0].url, "https://api.example.com/1");
        assert_eq!(recorded[1].method, HttpMethod::Delete);
        assert_eq!(recorded[1].url, "https://api.example.com/2");
    }

    #[test]
    fn fake_transport_serves_matcher_responses_without_network_io() {
        let fake = FakeHttpTransport::new();
        fake.stub_matching(
            HttpMethod::Head,
            "/health",
            Ok(HttpResponse::new(204, Vec::new())),
        );
        fake.stub_matching(
            HttpMethod::Post,
            "/auth/refresh",
            Err(HttpError::Cancelled),
        );

        let health = fake
            .send(HttpRequest::new(
                HttpMethod::Head,
                "https://nonexistent.invalid/health",
            ))
            .expect("matcher response must require no network I/O");
        assert_eq!(health.status, 204);
        assert!(health.body.is_empty());

        let auth = fake.send(HttpRequest::new(
            HttpMethod::Post,
            "https://nonexistent.invalid/auth/refresh",
        ));
        assert_eq!(auth, Err(HttpError::Cancelled));
        assert_eq!(fake.request_count(), 2);
    }

    #[test]
    fn host_scoped_http_with_fake_transport_records_zero_requests_on_denial() {
        let fake = FakeHttpTransport::new();
        fake.push_response(Ok(HttpResponse::new(200, b"should-not-run".to_vec())));
        let scoped = HostScopedHttp::new(
            fake,
            HostPolicy::from_allowed_hosts(["api.example.com", "*.media.example.org"]),
        );

        let denied = scoped.send(HttpRequest::new(
            HttpMethod::Get,
            "https://other.example.org/stream",
        ));
        assert_eq!(
            denied,
            Err(HttpError::HostDenied {
                host: "other.example.org".into()
            })
        );
        assert_eq!(scoped.inner().request_count(), 0);
    }
}

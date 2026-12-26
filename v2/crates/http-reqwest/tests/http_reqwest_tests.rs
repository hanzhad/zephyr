//! Acceptance tests for the `http-reqwest` adapter crate (PR 0.4a).
//!
//! Expected public API in `http_reqwest`:
//! - `pub struct ReqwestTransport`
//!   - `pub fn new() -> Result<Self, http_port::HttpError>`
//!     (builds underlying `reqwest::Client` with `cookie_store(false)` and `rustls-tls`)
//!   - implements `http_port::HttpTransport`
//! - `pub fn validate_ip_ssrf(ip: std::net::IpAddr) -> Result<(), http_port::HttpError>`
//! - `pub fn should_strip_sensitive_headers(from_url: &str, to_url: &str) -> bool`
//!
//! Expected `v2/crates/http-reqwest/Cargo.toml` dependencies:
//! - `http-port = { path = "../http-port" }`
//! - `reqwest.workspace = true`

use http_port::{HttpError, HttpMethod, HttpRequest, HttpTransport};
use http_reqwest::{should_strip_sensitive_headers, validate_ip_ssrf, ReqwestTransport};
use std::net::IpAddr;

#[test]
fn validate_ip_ssrf_rejects_loopback_private_link_local_and_unspecified() {
    let blocked = [
        // Loopback
        "127.0.0.1",
        "::1",
        // Private RFC 1918
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        // Link-local / cloud metadata
        "169.254.169.254",
        "fe80::1",
        // Unspecified
        "0.0.0.0",
        "::",
    ];

    for raw in blocked {
        let ip: IpAddr = raw.parse().expect("valid IP literal");
        let err = validate_ip_ssrf(ip).expect_err(&format!("expected SsrfBlocked for {raw}"));
        assert!(
            matches!(err, HttpError::SsrfBlocked { .. }),
            "expected HttpError::SsrfBlocked for {raw}, got {err:?}"
        );
    }
}

#[test]
fn validate_ip_ssrf_allows_public_ip() {
    let ip: IpAddr = "93.184.216.34".parse().expect("valid public IPv4");
    assert_eq!(validate_ip_ssrf(ip), Ok(()));
}

#[test]
fn should_strip_sensitive_headers_detects_cross_origin_redirects() {
    // Scheme change
    assert!(should_strip_sensitive_headers(
        "https://api.example.com/v1/resource",
        "http://api.example.com/v1/resource",
    ));
    // Host change
    assert!(should_strip_sensitive_headers(
        "https://api.example.com/v1/resource",
        "https://cdn.example.com/v1/resource",
    ));
    // Port change
    assert!(should_strip_sensitive_headers(
        "https://api.example.com:443/v1/resource",
        "https://api.example.com:8443/v1/resource",
    ));
    assert!(should_strip_sensitive_headers(
        "http://api.example.com/v1/resource",
        "http://api.example.com:8080/v1/resource",
    ));
}

#[test]
fn should_strip_sensitive_headers_preserves_on_same_origin_redirects() {
    assert!(!should_strip_sensitive_headers(
        "https://api.example.com/v1/old",
        "https://api.example.com/v1/new?ok=1",
    ));
    // Default port equivalence
    assert!(!should_strip_sensitive_headers(
        "https://api.example.com:443/v1/old",
        "https://api.example.com/v1/new",
    ));
    assert!(!should_strip_sensitive_headers(
        "http://api.example.com/v1/old",
        "http://api.example.com:80/v1/new",
    ));
}

#[test]
fn reqwest_transport_implements_http_transport_and_blocks_ssrf_offline() {
    let transport = ReqwestTransport::new().expect("ReqwestTransport::new should succeed");

    // Compile-time check that ReqwestTransport implements http_port::HttpTransport.
    let transport_ref: &dyn HttpTransport = &transport;

    let blocked_urls = [
        "http://127.0.0.1:1/test",
        "http://169.254.169.254/latest/meta-data/",
    ];

    for url in blocked_urls {
        let err = transport_ref
            .send(HttpRequest::new(HttpMethod::Get, url))
            .expect_err(&format!("expected SsrfBlocked for {url}"));
        assert!(
            matches!(err, HttpError::SsrfBlocked { .. }),
            "expected HttpError::SsrfBlocked for {url}, got {err:?}"
        );
    }
}

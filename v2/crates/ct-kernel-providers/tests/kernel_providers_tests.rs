//! Acceptance contract tests for `ct-kernel-providers` (PR 0.6a).
//!
//! Expected crate dependencies in `v2/crates/ct-kernel-providers/Cargo.toml`:
//! ```toml
//! [dependencies]
//! contracts = { path = "../contracts" }
//! http-port = { path = "../http-port", features = ["fake"] }
//! provider-mock = { path = "../provider-mock" }
//! provider-testkit = { path = "../provider-testkit" }
//! ```
//!
//! Expected public API in `v2/crates/ct-kernel-providers/src/lib.rs`:
//! - `pub fn verify_mock_provider_compliance()`
//!   Constructs a `provider_mock::MockProvider` and runs
//!   `provider_testkit::run_provider_compliance_suite(&provider)`.
//!   Panics on any compliance violation.
//!
//! - `pub fn verify_drm_unsupported_rejection()`
//!   Verifies that `provider_mock::MockProvider::resolve_stream("mock-movie-2")`
//!   (a `DrmScheme::Widevine` item) returns
//!   `Err(contracts::provider::ProviderError::DrmUnsupported { scheme: DrmScheme::Widevine })`.
//!   Panics if resolution succeeds or returns a different error variant/scheme.
//!
//! - `pub fn verify_host_scoped_fake_http()`
//!   Wraps `http_port::fake::FakeHttpTransport` with `http_port::HostScopedHttp`
//!   and a `http_port::HostPolicy` derived from the provider's allowed hosts.
//!   Verifies that:
//!   1. A request to an allowed host succeeds and is recorded by `FakeHttpTransport`.
//!   2. A valid unlisted host returns `Err(http_port::HttpError::HostDenied { host })`,
//!      while malformed URLs, disallowed schemes, and host-confusion/SSRF authorities return
//!      `Err(http_port::HttpError::SsrfBlocked { .. })` without reaching `FakeHttpTransport`
//!      (recorded request count does not increase).
//!   Panics on any policy or transport contract violation.

use ct_kernel_providers::{
    verify_drm_unsupported_rejection, verify_host_scoped_fake_http,
    verify_mock_provider_compliance,
};

#[test]
fn mock_provider_passes_compliance_suite() {
    let f: fn() = verify_mock_provider_compliance;
    assert_eq!(f(), ());
}

#[test]
fn drm_unsupported_rejection_is_enforced() {
    let f: fn() = verify_drm_unsupported_rejection;
    assert_eq!(f(), ());
}

#[test]
fn host_scoped_fake_http_enforces_allowlist_and_ssrf_blocks() {
    let f: fn() = verify_host_scoped_fake_http;
    assert_eq!(f(), ());
}

#[test]
fn all_kernel_provider_contracts_are_repeatable_and_deterministic() {
    for _ in 0..2 {
        assert_eq!(verify_mock_provider_compliance(), ());
        assert_eq!(verify_drm_unsupported_rejection(), ());
        assert_eq!(verify_host_scoped_fake_http(), ());
    }
}

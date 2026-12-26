//! Wave 2 slice `P1` acceptance tests for `provider-sweettv`.
//!
//! Public API contract verified by this suite (in addition to `SweetTvProvider::new`):
//! - `SweetTvProvider<T>` implements `std::fmt::Debug` without requiring `T: Debug`
//!   and never emits raw access/refresh tokens in `Debug` output.
//! - `pub fn with_manifest_sink(self, sink: Arc<dyn contracts::data::AssetManifestSink>) -> Self`
//!   - Registers allowed poster URLs (`AssetVariant::Poster`) and logo URLs (`AssetVariant::Logo`)
//!     from catalog item wire fields `poster_url` and `logo_url`.
//!   - Sets `MediaItem::poster_asset = Some(id)` when a valid allowed `poster_url` is registered.
//!   - Drops/ignores URLs whose host is not allowed by `HostScopedHttp`'s `HostPolicy` or fails
//!     SSRF checks, leaving `poster_asset = None`.
//! - `pub fn with_bearer_tokens(self, access_token: SecretValue, refresh_token: SecretValue) -> Self`
//!   - Attaches `Authorization: Bearer <access_token>` to provider API requests.
//!   - On HTTP `401`, concurrent callers share a singleflight `POST {base_url}/v1/auth/refresh`
//!     request (JSON body containing the refresh token), store the rotated token(s), and retry
//!     the original request at most once.
//!   - If the retry also returns HTTP `401`, returns `ProviderError::AuthRequired` without
//!     triggering a second refresh.
//! - Widevine/PlayReady/FairPlay DRM fail-fast returns `ProviderError::DrmUnsupported`
//!   deterministically after exactly one HTTP request (`request_count == 1`).
//! - Error `Debug` output never leaks raw access or refresh token canaries.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;

use contracts::common::{AssetId, AssetVariant};
use contracts::data::{AssetManifestSink, SecretValue};
use contracts::provider::{DrmScheme, MediaProvider, ProviderError, ProviderId};
use http_port::fake::FakeHttpTransport;
use http_port::{HostPolicy, HostScopedHttp, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport};
use provider_sweettv::SweetTvProvider;

const DEFAULT_BASE_URL: &str = "https://api.sweet.tv";
const ALLOWED_HOSTS: &[&str] = &["api.sweet.tv", "*.sweet.tv"];

const ACCESS_CANARY: &str = "CANARY_STV_ACCESS_TOKEN_99112233";
const REFRESH_CANARY: &str = "CANARY_STV_REFRESH_TOKEN_44556677";
const ROTATED_ACCESS_CANARY: &str = "CANARY_STV_ROTATED_ACCESS_88776655";
const ROTATED_REFRESH_CANARY: &str = "CANARY_STV_ROTATED_REFRESH_11223344";

#[derive(Default)]
struct RecordingManifestSink {
    entries: Mutex<Vec<(AssetId, AssetVariant, String)>>,
}

impl RecordingManifestSink {
    fn entries(&self) -> Vec<(AssetId, AssetVariant, String)> {
        self.entries
            .lock()
            .expect("recording manifest sink mutex")
            .clone()
    }
}

impl AssetManifestSink for RecordingManifestSink {
    fn register_url(&self, id: &AssetId, variant: AssetVariant, url: &str) {
        self.entries
            .lock()
            .expect("recording manifest sink mutex")
            .push((id.clone(), variant, url.to_string()));
    }
}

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

fn header_value<'a>(req: &'a HttpRequest, name: &str) -> Option<&'a str> {
    req.headers.iter().find_map(|(k, v)| {
        if k.eq_ignore_ascii_case(name) {
            Some(v.as_str())
        } else {
            None
        }
    })
}

fn assert_no_canary_leak(label: &str, text: &str) {
    for canary in [
        ACCESS_CANARY,
        REFRESH_CANARY,
        ROTATED_ACCESS_CANARY,
        ROTATED_REFRESH_CANARY,
    ] {
        assert!(
            !text.contains(canary),
            "{label} leaked raw token canary {canary:?}: {text}"
        );
    }
}

#[derive(Clone)]
struct SingleflightRefreshTransport {
    barrier: Arc<Barrier>,
    refresh_calls: Arc<AtomicUsize>,
    catalog_initial_calls: Arc<AtomicUsize>,
    catalog_retry_calls: Arc<AtomicUsize>,
    recorded: Arc<Mutex<Vec<HttpRequest>>>,
    fail_retry_with_401: bool,
}

impl SingleflightRefreshTransport {
    fn new(concurrency: usize, fail_retry_with_401: bool) -> Self {
        Self {
            barrier: Arc::new(Barrier::new(concurrency)),
            refresh_calls: Arc::new(AtomicUsize::new(0)),
            catalog_initial_calls: Arc::new(AtomicUsize::new(0)),
            catalog_retry_calls: Arc::new(AtomicUsize::new(0)),
            recorded: Arc::new(Mutex::new(Vec::new())),
            fail_retry_with_401,
        }
    }

    fn refresh_calls(&self) -> usize {
        self.refresh_calls.load(Ordering::SeqCst)
    }

    fn catalog_initial_calls(&self) -> usize {
        self.catalog_initial_calls.load(Ordering::SeqCst)
    }

    fn catalog_retry_calls(&self) -> usize {
        self.catalog_retry_calls.load(Ordering::SeqCst)
    }

    fn recorded(&self) -> Vec<HttpRequest> {
        self.recorded.lock().expect("recorded mutex").clone()
    }
}

impl HttpTransport for SingleflightRefreshTransport {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        self.recorded
            .lock()
            .expect("recorded mutex")
            .push(request.clone());

        if request.method == HttpMethod::Post && request.url.contains("/v1/auth/refresh") {
            let _ = self.refresh_calls.fetch_add(1, Ordering::SeqCst);
            let body = format!(
                r#"{{"access_token":"{ROTATED_ACCESS_CANARY}","refresh_token":"{ROTATED_REFRESH_CANARY}"}}"#
            );
            return Ok(json_response(200, &body));
        }

        if request.method == HttpMethod::Get && request.url.contains("/v1/catalog") {
            let auth = header_value(&request, "authorization").unwrap_or_default();
            if auth == format!("Bearer {ACCESS_CANARY}") {
                let _ = self.catalog_initial_calls.fetch_add(1, Ordering::SeqCst);
                self.barrier.wait();
                return Ok(json_response(401, r#"{"error":"expired"}"#));
            }
            if auth == format!("Bearer {ROTATED_ACCESS_CANARY}") {
                let _ = self.catalog_retry_calls.fetch_add(1, Ordering::SeqCst);
                if self.fail_retry_with_401 {
                    return Ok(json_response(401, r#"{"error":"revoked"}"#));
                }
                return Ok(json_response(
                    200,
                    r#"{"items":[{"id":"stv-1","kind":"live_channel","title":"News","category":null,"duration_sec":null,"drm_scheme":"none"}]}"#,
                ));
            }
            return Err(HttpError::Transport {
                message: "unexpected Authorization header on /v1/catalog".to_string(),
            });
        }

        Err(HttpError::Transport {
            message: format!("unhandled request: {:?} {}", request.method, request.url),
        })
    }
}

#[test]
fn with_manifest_sink_registers_allowed_poster_and_logo_urls_and_sets_poster_asset() {
    let transport = FakeHttpTransport::new();
    let catalog = r#"{
      "items": [
        {
          "id": "stv-live-1",
          "kind": "live_channel",
          "title": "UA News HD",
          "category": "News",
          "poster_url": "https://api.sweet.tv/img/stv-live-1.jpg",
          "logo_url": "https://cdn.sweet.tv/logos/stv-live-1.png",
          "duration_sec": null,
          "drm_scheme": "none"
        },
        {
          "id": "stv-live-disallowed",
          "kind": "live_channel",
          "title": "Disallowed Art Channel",
          "category": "News",
          "poster_url": "https://evil.example.com/poster.jpg",
          "logo_url": "http://169.254.169.254/latest/meta-data/",
          "duration_sec": null,
          "drm_scheme": "none"
        },
        {
          "id": "stv-movie-no-art",
          "kind": "movie",
          "title": "No Artwork Movie",
          "category": "Documentary",
          "duration_sec": 5400,
          "drm_scheme": "none"
        }
      ]
    }"#;
    transport.stub_matching(
        HttpMethod::Get,
        "/v1/catalog",
        Ok(json_response(200, catalog)),
    );

    let sink = Arc::new(RecordingManifestSink::default());
    let sink_trait: Arc<dyn AssetManifestSink> = sink.clone();
    let provider = make_provider(transport, DEFAULT_BASE_URL).with_manifest_sink(sink_trait);

    let items = provider
        .fetch_catalog("all")
        .expect("catalog fetch should succeed");
    assert_eq!(items.len(), 3);

    let live = items
        .iter()
        .find(|item| item.id == "stv-live-1")
        .expect("stv-live-1 present");
    let poster_id = live
        .poster_asset
        .as_ref()
        .expect("allowed poster_url must set poster_asset to Some");

    let disallowed = items
        .iter()
        .find(|item| item.id == "stv-live-disallowed")
        .expect("stv-live-disallowed present");
    assert_eq!(
        disallowed.poster_asset, None,
        "disallowed poster_url must not set poster_asset"
    );

    let no_art = items
        .iter()
        .find(|item| item.id == "stv-movie-no-art")
        .expect("stv-movie-no-art present");
    assert_eq!(no_art.poster_asset, None);

    let entries = sink.entries();
    assert!(
        entries.iter().any(|(id, variant, url)| {
            id == poster_id
                && *variant == AssetVariant::Poster
                && url == "https://api.sweet.tv/img/stv-live-1.jpg"
        }),
        "sink must register allowed poster URL matching poster_asset; got {entries:?}"
    );
    assert!(
        entries.iter().any(|(_, variant, url)| {
            *variant == AssetVariant::Logo
                && url == "https://cdn.sweet.tv/logos/stv-live-1.png"
        }),
        "sink must register allowed wildcard-host logo URL; got {entries:?}"
    );
    assert!(
        entries
            .iter()
            .all(|(_, _, url)| !url.contains("evil.example.com") && !url.contains("169.254.169.254")),
        "sink must never register disallowed or SSRF URLs; got {entries:?}"
    );
}

#[test]
fn concurrent_401_responses_share_singleflight_refresh_and_retry_once() {
    const THREADS: usize = 4;

    let transport = SingleflightRefreshTransport::new(THREADS, false);
    let policy = HostPolicy::from_allowed_hosts(ALLOWED_HOSTS.iter().copied());
    let http = HostScopedHttp::new(transport.clone(), policy);
    let provider = Arc::new(
        SweetTvProvider::new(http, DEFAULT_BASE_URL).with_bearer_tokens(
            SecretValue::new(ACCESS_CANARY),
            SecretValue::new(REFRESH_CANARY),
        ),
    );

    let mut handles = Vec::with_capacity(THREADS);
    for _ in 0..THREADS {
        let p = Arc::clone(&provider);
        handles.push(thread::spawn(move || p.fetch_catalog("all")));
    }

    for handle in handles {
        let items = handle
            .join()
            .expect("worker thread should not panic")
            .expect("catalog fetch should succeed after singleflight refresh");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "stv-1");
    }

    assert_eq!(
        transport.refresh_calls(),
        1,
        "concurrent 401s must trigger exactly ONE refresh call"
    );
    assert_eq!(transport.catalog_initial_calls(), THREADS);
    assert_eq!(
        transport.catalog_retry_calls(),
        THREADS,
        "each concurrent caller must retry exactly once with rotated access token"
    );

    let recorded = transport.recorded();
    let refresh_req = recorded
        .iter()
        .find(|req| req.method == HttpMethod::Post && req.url.contains("/v1/auth/refresh"))
        .expect("refresh request recorded");
    let body_str = String::from_utf8_lossy(&refresh_req.body);
    assert!(
        body_str.contains(REFRESH_CANARY),
        "refresh request must carry the refresh token"
    );
}

#[test]
fn repeated_401_after_refresh_fails_without_second_refresh() {
    let transport = SingleflightRefreshTransport::new(1, true);
    let policy = HostPolicy::from_allowed_hosts(ALLOWED_HOSTS.iter().copied());
    let http = HostScopedHttp::new(transport.clone(), policy);
    let provider = SweetTvProvider::new(http, DEFAULT_BASE_URL).with_bearer_tokens(
        SecretValue::new(ACCESS_CANARY),
        SecretValue::new(REFRESH_CANARY),
    );

    let err = provider
        .fetch_catalog("all")
        .expect_err("persistent 401 after refresh must return AuthRequired");
    assert_eq!(
        err,
        ProviderError::AuthRequired {
            provider: ProviderId("sweettv".to_string())
        }
    );
    assert_eq!(transport.refresh_calls(), 1);
    assert_eq!(transport.catalog_initial_calls(), 1);
    assert_eq!(transport.catalog_retry_calls(), 1);
}

#[test]
fn widevine_drm_fails_fast_with_single_request() {
    let transport = FakeHttpTransport::new();
    let body = r#"{
      "media_id": "stv-widevine-1",
      "uri": "https://stream.sweet.tv/dash/stv-widevine-1.mpd",
      "drm_scheme": "widevine",
      "expires_at_epoch_sec": 1767312000,
      "is_live": false
    }"#;
    transport.stub_matching(
        HttpMethod::Get,
        "/v1/stream/stv-widevine-1",
        Ok(json_response(200, body)),
    );
    let provider = make_provider(transport.clone(), DEFAULT_BASE_URL);

    let err = provider
        .resolve_stream("stv-widevine-1")
        .expect_err("Widevine stream must fail fast");
    assert_eq!(
        err,
        ProviderError::DrmUnsupported {
            scheme: DrmScheme::Widevine
        }
    );
    assert_eq!(
        transport.request_count(),
        1,
        "Widevine fail-fast must execute exactly one HTTP request"
    );
}

#[test]
fn debug_and_error_outputs_never_leak_raw_tokens() {
    let transport = FakeHttpTransport::new();
    let mut responses: VecDeque<Result<HttpResponse, HttpError>> = VecDeque::new();
    // 1. Catalog returns 401 -> triggers refresh
    responses.push_back(Ok(json_response(401, r#"{"error":"expired"}"#)));
    // 2. Refresh fails with 500 echoing raw tokens in body
    responses.push_back(Ok(json_response(
        500,
        &format!(r#"{{"error":"bad {ACCESS_CANARY} {REFRESH_CANARY}"}}"#),
    )));
    // 3. Subsequent catalog fails with 500 echoing canary in body
    responses.push_back(Ok(json_response(
        500,
        &format!(r#"{{"error":"echo {ACCESS_CANARY}"}}"#),
    )));
    // 4. Refresh returns malformed JSON containing canary
    responses.push_back(Ok(json_response(401, r#"{"error":"expired"}"#)));
    responses.push_back(Ok(json_response(
        200,
        &format!("{{not-json {REFRESH_CANARY}"),
    )));

    while let Some(resp) = responses.pop_front() {
        transport.push_response(resp);
    }

    let policy = HostPolicy::from_allowed_hosts(ALLOWED_HOSTS.iter().copied());
    let http = HostScopedHttp::new(transport, policy);
    let provider = SweetTvProvider::new(http, DEFAULT_BASE_URL).with_bearer_tokens(
        SecretValue::new(ACCESS_CANARY),
        SecretValue::new(REFRESH_CANARY),
    );

    assert_no_canary_leak("SweetTvProvider Debug", &format!("{provider:?}"));

    let err_refresh_500 = provider
        .fetch_catalog("all")
        .expect_err("refresh 500 must fail");
    assert_no_canary_leak("refresh 500 error Debug", &format!("{err_refresh_500:?}"));

    let err_catalog_500 = provider
        .fetch_catalog("all")
        .expect_err("catalog 500 must fail");
    assert_no_canary_leak("catalog 500 error Debug", &format!("{err_catalog_500:?}"));

    let err_malformed_refresh = provider
        .fetch_catalog("all")
        .expect_err("malformed refresh JSON must fail");
    assert_no_canary_leak(
        "malformed refresh JSON error Debug",
        &format!("{err_malformed_refresh:?}"),
    );
}


//! Failing `[test-writer]` integration tests for KA-8c (`SweetTvStreamResolver`):
//! 1. `app::SweetTvHttpPost` trait for deterministic injectable JSON POST transport.
//! 2. `app::SweetTvStreamResolver` implementing `app::LiveStreamResolver` with:
//!    - `SweetTvStreamResolver::with_transport(tokens_path: Option<PathBuf>, transport: Arc<dyn SweetTvHttpPost>) -> Self`
//!    - `SweetTvStreamResolver::from_default_env() -> Self`
//! 3. Read-only loading of `tokens.sweettv.access_token` and `tokens.sweettv.refresh_token`
//!    from JSON without ever modifying the file on disk.
//! 4. `MediaKind::LiveChannel` -> `POST https://api.sweet.tv/TvService/OpenStream.json`
//!    with `channel_id` (`i64`), `accept_scheme: ["HTTP_HLS", "HTTP_DASH"]`,
//!    `multistream: true`, and bearer token.
//! 5. `MediaKind::Movie` (VOD) -> `POST https://api.sweet.tv/MovieService/GetLink.json`
//!    with `movie_id` (`i64`), `owner_id: 0`, `video_quality_id: 2`,
//!    `audio_track: -1`, `preferred_link_type: 0`, `subtitle: "all"`.
//! 6. URL parsing for `http_stream.host.address` + `http_stream.url` and top-level `url`,
//!    passing through `http://`/`https://` URLs and rejecting disallowed schemes,
//!    empty host/url, invalid JSON, and non-numeric `item.id`.
//! 7. HTTP `401` single retry after refreshing via
//!    `POST https://api.sweet.tv/AuthenticationService/Token.json` in RAM without
//!    writing to `tokens.json`.
//! 8. Graceful `Err(...)` when `tokens.json` is absent or missing `access_token`.
//!
//! Note on existing item enum: `v2/crates/contracts/src/provider.rs` defines
//! `MediaKind::{LiveChannel, Movie, Series, Episode}` (there are no `Live`/`Vod` variants).

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use app::{LiveStreamResolver, SweetTvHttpPost, SweetTvStreamResolver};
use contracts::provider::{DrmScheme, MediaItem, MediaKind, ProviderId};

const OPEN_STREAM_URL: &str = "https://api.sweet.tv/TvService/OpenStream.json";
const GET_LINK_URL: &str = "https://api.sweet.tv/MovieService/GetLink.json";
const TOKEN_REFRESH_URL: &str = "https://api.sweet.tv/AuthenticationService/Token.json";

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempTokenFile {
    path: PathBuf,
}

impl TempTokenFile {
    fn write(contents: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "zephyr_ka8c_tokens_{}_{}.json",
            std::process::id(),
            id
        ));
        fs::write(&path, contents).expect("write temp tokens file");
        Self { path }
    }

    fn path(&self) -> &PathBuf {
        &self.path
    }
}

impl Drop for TempTokenFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecordedPost {
    url: String,
    body_json: String,
    bearer: Option<String>,
}

struct MockTransport {
    responses: Mutex<VecDeque<Result<(u16, String), String>>>,
    calls: Mutex<Vec<RecordedPost>>,
}

impl MockTransport {
    fn new(responses: Vec<Result<(u16, String), String>>) -> Self {
        Self {
            responses: Mutex::new(VecDeque::from(responses)),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<RecordedPost> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl SweetTvHttpPost for MockTransport {
    fn post_json(
        &self,
        url: &str,
        body_json: &str,
        bearer: Option<&str>,
    ) -> Result<(u16, String), String> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RecordedPost {
                url: url.to_owned(),
                body_json: body_json.to_owned(),
                bearer: bearer.map(str::to_owned),
            });
        self.responses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
            .unwrap_or_else(|| Err("unexpected extra HTTP POST call".to_owned()))
    }
}

fn make_item(id: &str, kind: MediaKind, title: &str) -> MediaItem {
    MediaItem {
        id: id.to_owned(),
        provider: ProviderId("sweettv".to_owned()),
        kind,
        title: title.to_owned(),
        category: None,
        poster_asset: None,
        duration_sec: None,
        drm_scheme: DrmScheme::None,
    }
}

fn compact_json(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_ascii_whitespace()).collect()
}

fn tokens_json_with(access_token: &str, refresh_token: Option<&str>) -> String {
    match refresh_token {
        Some(refresh) => format!(
            r#"{{"tokens":{{"sweettv":{{"access_token":"{access_token}","refresh_token":"{refresh}"}}}}}}"#
        ),
        None => format!(
            r#"{{"tokens":{{"sweettv":{{"access_token":"{access_token}"}}}}}}"#
        ),
    }
}

#[test]
fn live_channel_posts_open_stream_with_bearer_and_combines_host_and_url() {
    let original = tokens_json_with("access-live-1", Some("refresh-live-1"));
    let tokens = TempTokenFile::write(&original);
    let transport = Arc::new(MockTransport::new(vec![Ok((
        200,
        r#"{"http_stream":{"host":{"address":"cdn1.sweet.tv"},"url":"/live/101/playlist.m3u8"}}"#
            .to_owned(),
    ))]));

    let resolver =
        SweetTvStreamResolver::with_transport(Some(tokens.path().clone()), transport.clone());
    let item = make_item("101", MediaKind::LiveChannel, "Channel 101");

    let url = resolver
        .resolve_item(&item)
        .expect("live channel should resolve stream URL");
    assert_eq!(url, "https://cdn1.sweet.tv/live/101/playlist.m3u8");

    let calls = transport.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].url, OPEN_STREAM_URL);
    assert_eq!(calls[0].bearer.as_deref(), Some("access-live-1"));

    let body = compact_json(&calls[0].body_json);
    assert!(body.contains(r#""channel_id":101"#), "body={body}");
    assert!(body.contains(r#""accept_scheme""#), "body={body}");
    assert!(body.contains(r#""HTTP_HLS""#), "body={body}");
    assert!(body.contains(r#""HTTP_DASH""#), "body={body}");
    assert!(body.contains(r#""multistream":true"#), "body={body}");

    let after = fs::read_to_string(tokens.path()).expect("read tokens after resolve");
    assert_eq!(after, original);
}

#[test]
fn vod_movie_posts_get_link_with_expected_fields_and_returns_top_level_url() {
    let tokens = TempTokenFile::write(&tokens_json_with("access-vod-1", None));
    let transport = Arc::new(MockTransport::new(vec![Ok((
        200,
        r#"{"url":"https://vod.sweet.tv/movie/55512/master.m3u8"}"#.to_owned(),
    ))]));

    let resolver =
        SweetTvStreamResolver::with_transport(Some(tokens.path().clone()), transport.clone());
    let item = make_item("55512", MediaKind::Movie, "Sample Movie");

    let url = resolver
        .resolve_item(&item)
        .expect("movie should resolve stream URL");
    assert_eq!(url, "https://vod.sweet.tv/movie/55512/master.m3u8");

    let calls = transport.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].url, GET_LINK_URL);
    assert_eq!(calls[0].bearer.as_deref(), Some("access-vod-1"));

    let body = compact_json(&calls[0].body_json);
    assert!(body.contains(r#""movie_id":55512"#), "body={body}");
    assert!(body.contains(r#""owner_id":0"#), "body={body}");
    assert!(body.contains(r#""video_quality_id":2"#), "body={body}");
    assert!(body.contains(r#""audio_track":-1"#), "body={body}");
    assert!(body.contains(r#""preferred_link_type":0"#), "body={body}");
    assert!(body.contains(r#""subtitle":"all""#), "body={body}");
}

#[test]
fn http_stream_url_passthrough_and_host_normalization() {
    let tokens = TempTokenFile::write(&tokens_json_with("access-norm", None));
    let transport = Arc::new(MockTransport::new(vec![
        Ok((
            200,
            r#"{"http_stream":{"host":{"address":"cdn.sweet.tv"},"url":"https://direct.sweet.tv/stream.m3u8"}}"#
                .to_owned(),
        )),
        Ok((
            200,
            r#"{"http_stream":{"host":{"address":"https://cdn2.sweet.tv/"},"url":"/hls/ch.m3u8"}}"#
                .to_owned(),
        )),
        Ok((
            200,
            r#"{"http_stream":{"host":{"address":"cdn3.sweet.tv"},"url":"hls/ch.m3u8"}}"#.to_owned(),
        )),
        Ok((
            200,
            r#"{"url":"http://legacy.sweet.tv/ch.m3u8"}"#.to_owned(),
        )),
    ]));

    let resolver =
        SweetTvStreamResolver::with_transport(Some(tokens.path().clone()), transport.clone());
    let item = make_item("42", MediaKind::LiveChannel, "Norm");

    assert_eq!(
        resolver.resolve_item(&item).expect("https passthrough"),
        "https://direct.sweet.tv/stream.m3u8"
    );
    assert_eq!(
        resolver.resolve_item(&item).expect("host with scheme and trailing slash"),
        "https://cdn2.sweet.tv/hls/ch.m3u8"
    );
    assert_eq!(
        resolver.resolve_item(&item).expect("relative path without leading slash"),
        "https://cdn3.sweet.tv/hls/ch.m3u8"
    );
    assert_eq!(
        resolver.resolve_item(&item).expect("http top-level passthrough"),
        "http://legacy.sweet.tv/ch.m3u8"
    );
}

#[test]
fn rejects_disallowed_schemes_empty_host_or_url_and_invalid_json() {
    let tokens = TempTokenFile::write(&tokens_json_with("access-bad", None));
    let cases = vec![
        r#"{"url":"javascript:alert(1)"}"#,
        r#"{"url":"file:///etc/passwd"}"#,
        r#"{"url":"ftp://cdn.sweet.tv/a.m3u8"}"#,
        r#"{"http_stream":{"host":{"address":""},"url":"/live/1.m3u8"}}"#,
        r#"{"http_stream":{"host":{"address":"cdn.sweet.tv"},"url":""}}"#,
        r#"{"url":""}"#,
        r#"not-valid-json{"#,
        r#"{}"#,
    ];

    let responses = cases
        .iter()
        .map(|body| Ok((200, (*body).to_owned())))
        .collect();
    let transport = Arc::new(MockTransport::new(responses));
    let resolver =
        SweetTvStreamResolver::with_transport(Some(tokens.path().clone()), transport.clone());
    let item = make_item("7", MediaKind::LiveChannel, "Bad Payload");

    for raw in cases {
        let res = resolver.resolve_item(&item);
        assert!(res.is_err(), "expected Err for response payload: {raw}");
    }
}

#[test]
fn rejects_non_numeric_item_id_without_http_calls() {
    let tokens = TempTokenFile::write(&tokens_json_with("access-id", None));
    let transport = Arc::new(MockTransport::new(vec![]));
    let resolver =
        SweetTvStreamResolver::with_transport(Some(tokens.path().clone()), transport.clone());

    for bad_id in ["abc", "", "12.34", "101abc"] {
        let item = make_item(bad_id, MediaKind::LiveChannel, "Bad Id");
        assert!(
            resolver.resolve_item(&item).is_err(),
            "expected Err for non-numeric id {bad_id:?}"
        );
    }
    assert!(transport.calls().is_empty());
}

#[test]
fn http_401_with_refresh_token_refreshes_once_in_ram_without_modifying_file() {
    let original = tokens_json_with("stale-access", Some("refresh-xyz"));
    let tokens = TempTokenFile::write(&original);
    let transport = Arc::new(MockTransport::new(vec![
        Ok((401, r#"{"error":"unauthorized"}"#.to_owned())),
        Ok((
            200,
            r#"{"access_token":"fresh-access","refresh_token":"fresh-refresh"}"#.to_owned(),
        )),
        Ok((
            200,
            r#"{"http_stream":{"host":{"address":"cdn.sweet.tv"},"url":"/live/10/index.m3u8"}}"#
                .to_owned(),
        )),
        Ok((
            200,
            r#"{"http_stream":{"host":{"address":"cdn.sweet.tv"},"url":"/live/11/index.m3u8"}}"#
                .to_owned(),
        )),
    ]));

    let resolver =
        SweetTvStreamResolver::with_transport(Some(tokens.path().clone()), transport.clone());
    let item1 = make_item("10", MediaKind::LiveChannel, "Ch 10");
    let item2 = make_item("11", MediaKind::LiveChannel, "Ch 11");

    let url1 = resolver
        .resolve_item(&item1)
        .expect("should refresh and retry on 401");
    assert_eq!(url1, "https://cdn.sweet.tv/live/10/index.m3u8");

    let url2 = resolver
        .resolve_item(&item2)
        .expect("subsequent call should reuse refreshed in-RAM token");
    assert_eq!(url2, "https://cdn.sweet.tv/live/11/index.m3u8");

    let calls = transport.calls();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0].url, OPEN_STREAM_URL);
    assert_eq!(calls[0].bearer.as_deref(), Some("stale-access"));

    assert_eq!(calls[1].url, TOKEN_REFRESH_URL);
    assert!(
        compact_json(&calls[1].body_json).contains(r#""refresh_token":"refresh-xyz""#),
        "refresh body={}",
        calls[1].body_json
    );

    assert_eq!(calls[2].url, OPEN_STREAM_URL);
    assert_eq!(calls[2].bearer.as_deref(), Some("fresh-access"));

    assert_eq!(calls[3].url, OPEN_STREAM_URL);
    assert_eq!(calls[3].bearer.as_deref(), Some("fresh-access"));

    let after = fs::read_to_string(tokens.path()).expect("read tokens after refresh");
    assert_eq!(after, original);
}

#[test]
fn http_401_without_refresh_token_fails_without_calling_token_endpoint() {
    let tokens = TempTokenFile::write(&tokens_json_with("stale-access", None));
    let transport = Arc::new(MockTransport::new(vec![Ok((
        401,
        r#"{"error":"unauthorized"}"#.to_owned(),
    ))]));

    let resolver =
        SweetTvStreamResolver::with_transport(Some(tokens.path().clone()), transport.clone());
    let item = make_item("10", MediaKind::LiveChannel, "Ch 10");

    assert!(resolver.resolve_item(&item).is_err());
    let calls = transport.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].url, OPEN_STREAM_URL);
}

#[test]
fn http_401_retries_only_once_when_refreshed_token_is_also_rejected() {
    let original = tokens_json_with("stale-access", Some("refresh-xyz"));
    let tokens = TempTokenFile::write(&original);
    let transport = Arc::new(MockTransport::new(vec![
        Ok((401, r#"{"error":"unauthorized"}"#.to_owned())),
        Ok((200, r#"{"access_token":"still-bad"}"#.to_owned())),
        Ok((401, r#"{"error":"still unauthorized"}"#.to_owned())),
    ]));

    let resolver =
        SweetTvStreamResolver::with_transport(Some(tokens.path().clone()), transport.clone());
    let item = make_item("10", MediaKind::LiveChannel, "Ch 10");

    assert!(resolver.resolve_item(&item).is_err());
    let calls = transport.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].url, OPEN_STREAM_URL);
    assert_eq!(calls[1].url, TOKEN_REFRESH_URL);
    assert_eq!(calls[2].url, OPEN_STREAM_URL);
    assert_eq!(calls[2].bearer.as_deref(), Some("still-bad"));

    let after = fs::read_to_string(tokens.path()).expect("read tokens after failed retry");
    assert_eq!(after, original);
}

#[test]
fn http_401_refresh_failure_returns_err_and_does_not_retry_stream() {
    let tokens = TempTokenFile::write(&tokens_json_with("stale-access", Some("refresh-xyz")));
    let transport = Arc::new(MockTransport::new(vec![
        Ok((401, r#"{"error":"unauthorized"}"#.to_owned())),
        Ok((500, r#"{"error":"server error"}"#.to_owned())),
    ]));

    let resolver =
        SweetTvStreamResolver::with_transport(Some(tokens.path().clone()), transport.clone());
    let item = make_item("10", MediaKind::LiveChannel, "Ch 10");

    assert!(resolver.resolve_item(&item).is_err());
    let calls = transport.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].url, OPEN_STREAM_URL);
    assert_eq!(calls[1].url, TOKEN_REFRESH_URL);
}

#[test]
fn non_401_http_error_returns_err_without_refresh() {
    let tokens = TempTokenFile::write(&tokens_json_with("access-ok", Some("refresh-xyz")));
    let transport = Arc::new(MockTransport::new(vec![Ok((
        503,
        r#"{"error":"unavailable"}"#.to_owned(),
    ))]));

    let resolver =
        SweetTvStreamResolver::with_transport(Some(tokens.path().clone()), transport.clone());
    let item = make_item("10", MediaKind::LiveChannel, "Ch 10");

    assert!(resolver.resolve_item(&item).is_err());
    assert_eq!(transport.calls().len(), 1);
}

#[test]
fn missing_tokens_file_or_missing_access_token_returns_err_without_http_calls() {
    let transport = Arc::new(MockTransport::new(vec![]));
    let item = make_item("10", MediaKind::LiveChannel, "Ch 10");

    let no_path = SweetTvStreamResolver::with_transport(None, transport.clone());
    assert!(no_path.resolve_item(&item).is_err());

    let missing_path = std::env::temp_dir().join(format!(
        "zephyr_ka8c_absent_{}.json",
        std::process::id()
    ));
    let absent = SweetTvStreamResolver::with_transport(Some(missing_path), transport.clone());
    assert!(absent.resolve_item(&item).is_err());

    let missing_field = TempTokenFile::write(r#"{"tokens":{"sweettv":{}}}"#);
    let no_token =
        SweetTvStreamResolver::with_transport(Some(missing_field.path().clone()), transport.clone());
    assert!(no_token.resolve_item(&item).is_err());

    let empty_token = TempTokenFile::write(&tokens_json_with("", Some("refresh-xyz")));
    let empty =
        SweetTvStreamResolver::with_transport(Some(empty_token.path().clone()), transport.clone());
    assert!(empty.resolve_item(&item).is_err());

    let invalid_json = TempTokenFile::write("{not json");
    let bad_file =
        SweetTvStreamResolver::with_transport(Some(invalid_json.path().clone()), transport.clone());
    assert!(bad_file.resolve_item(&item).is_err());

    assert!(transport.calls().is_empty());
}

#[test]
fn from_default_env_implements_live_stream_resolver_and_fails_gracefully_when_missing() {
    let missing_path = std::env::temp_dir().join(format!(
        "zephyr_ka8c_env_missing_{}.json",
        std::process::id()
    ));
    std::env::set_var("ZEPHYR_V1_TOKENS_PATH", &missing_path);
    let resolver: Arc<dyn LiveStreamResolver> = Arc::new(SweetTvStreamResolver::from_default_env());
    let item = make_item("10", MediaKind::LiveChannel, "Ch 10");
    let res = resolver.resolve_item(&item);
    std::env::remove_var("ZEPHYR_V1_TOKENS_PATH");

    assert!(res.is_err());
}

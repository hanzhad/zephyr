use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tvos_protocol::{
    CastOwner, ClientCommand, CommandErrorCode, CoreEvent, NavigationKey, PlayerSnapshot,
    PreviewFrame, TouchDeltaFrame,
};
use tvos_server::http::{
    HttpState, ImageFetchError, ImageFetchOutcome, ImageFetcher, MAX_IMAGE_PROXY_BYTES,
    attach_http_routes_with_proxy, image_cache_key_for_url, parse_curl_http_response,
};
use tvos_server::ws::{WsState, ws_handler};
use tvos_server::{BoxFuture, CoreBackend, HealthSnapshot, ServerConfig, start_server};

struct ProxyTestBackend {
    events_tx: broadcast::Sender<CoreEvent>,
    cache: Mutex<HashMap<String, Vec<u8>>>,
    allowlist: Vec<String>,
    health: Mutex<HealthSnapshot>,
    commands_seen: Mutex<Vec<ClientCommand>>,
}

impl ProxyTestBackend {
    fn new(allowlist: Vec<String>, health: HealthSnapshot) -> Self {
        let (events_tx, _) = broadcast::channel(64);
        Self {
            events_tx,
            cache: Mutex::new(HashMap::new()),
            allowlist,
            health: Mutex::new(health),
            commands_seen: Mutex::new(Vec::new()),
        }
    }

    fn seed_cache(&self, uri: &str, bytes: Vec<u8>) {
        self.cache
            .lock()
            .expect("cache lock")
            .insert(uri.to_owned(), bytes);
    }

    fn cache_len(&self) -> usize {
        self.cache.lock().expect("cache lock").len()
    }
}

impl CoreBackend for ProxyTestBackend {
    fn initial_connect_events(&self) -> Vec<CoreEvent> {
        vec![CoreEvent::welcome(PlayerSnapshot::idle(1_000), Vec::new())]
    }

    fn subscribe_events(&self) -> broadcast::Receiver<CoreEvent> {
        self.events_tx.subscribe()
    }

    fn handle_command(&self, cmd: ClientCommand) -> BoxFuture<'_, Vec<CoreEvent>> {
        Box::pin(async move {
            let reply = match &cmd {
                ClientCommand::SendText {
                    tx_id,
                    text,
                    submit,
                } => vec![CoreEvent::TextInput {
                    tx_id: *tx_id,
                    text: text.clone(),
                    submit: *submit,
                }],
                _ => Vec::new(),
            };
            self.commands_seen.lock().expect("cmd lock").push(cmd);
            reply
        })
    }

    fn handle_touch_delta(&self, _frame: TouchDeltaFrame) -> BoxFuture<'_, Vec<NavigationKey>> {
        Box::pin(async { Vec::new() })
    }

    fn capture_preview_frame(&self) -> BoxFuture<'_, Option<PreviewFrame>> {
        Box::pin(async { None })
    }

    fn tick_playback(&self) -> BoxFuture<'_, Option<PlayerSnapshot>> {
        Box::pin(async { None })
    }

    fn get_cache_webp(&self, cache_uri: &str) -> Option<Vec<u8>> {
        self.cache
            .lock()
            .expect("cache lock")
            .get(cache_uri)
            .cloned()
    }

    fn put_cache_webp(&self, cache_uri: &str, bytes: Vec<u8>) {
        self.cache
            .lock()
            .expect("cache lock")
            .insert(cache_uri.to_owned(), bytes);
    }

    fn image_proxy_allowlist(&self) -> Vec<String> {
        self.allowlist.clone()
    }

    fn health_info(&self) -> HealthSnapshot {
        self.health.lock().expect("health lock").clone()
    }
}

struct MockImageFetcher {
    fetch_count: AtomicUsize,
    urls_fetched: Mutex<Vec<String>>,
    responses: Mutex<HashMap<String, Result<ImageFetchOutcome, ImageFetchError>>>,
}

impl MockImageFetcher {
    fn new() -> Self {
        Self {
            fetch_count: AtomicUsize::new(0),
            urls_fetched: Mutex::new(Vec::new()),
            responses: Mutex::new(HashMap::new()),
        }
    }

    fn insert_ok(&self, url: &str, bytes: Vec<u8>) {
        self.responses
            .lock()
            .expect("responses lock")
            .insert(url.to_owned(), Ok(ImageFetchOutcome::Bytes(bytes)));
    }

    fn insert_redirect(&self, url: &str, location: &str) {
        self.responses.lock().expect("responses lock").insert(
            url.to_owned(),
            Ok(ImageFetchOutcome::Redirect {
                location: location.to_owned(),
            }),
        );
    }

    fn count(&self) -> usize {
        self.fetch_count.load(Ordering::SeqCst)
    }

    fn seen_urls(&self) -> Vec<String> {
        self.urls_fetched.lock().expect("urls lock").clone()
    }
}

impl ImageFetcher for MockImageFetcher {
    fn fetch(&self, url: &str) -> BoxFuture<'_, Result<ImageFetchOutcome, ImageFetchError>> {
        self.fetch_count.fetch_add(1, Ordering::SeqCst);
        self.urls_fetched
            .lock()
            .expect("urls lock")
            .push(url.to_owned());
        let res = self
            .responses
            .lock()
            .expect("responses lock")
            .get(url)
            .cloned()
            .unwrap_or_else(|| Err(ImageFetchError::Upstream("not mocked".to_owned())));
        Box::pin(async move { res })
    }
}

async fn http_get_with_headers(
    addr: SocketAddr,
    path: &str,
    extra_headers: &[(&str, &str)],
) -> (u16, Vec<(String, String)>, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).await.expect("connect tcp");
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.expect("write req");
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.expect("read resp");

    let split_idx = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("http header separator");
    let head = String::from_utf8_lossy(&buf[..split_idx]);
    let body = buf[split_idx + 4..].to_vec();

    let mut lines = head.lines();
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("numeric status");

    let headers = lines
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        })
        .collect();

    (status, headers, body)
}

fn header_val<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tvos-server-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[tokio::test]
async fn static_dist_and_cache_routes_support_etag_and_304_with_cache_control() {
    let dist_dir = temp_dir("dist-etag");
    let assets_dir = dist_dir.join("assets");
    std::fs::create_dir_all(&assets_dir).expect("create assets dir");
    std::fs::write(dist_dir.join("index.html"), b"<!doctype html><html><body>hi</body></html>")
        .expect("write index.html");
    std::fs::write(dist_dir.join("sw.js"), b"self.addEventListener('fetch', () => {});")
        .expect("write sw.js");
    std::fs::write(assets_dir.join("app.js"), b"console.info('app');")
        .expect("write app.js");
    std::fs::write(assets_dir.join("style.css"), b"body { color: #fff; }")
        .expect("write style.css");
    std::fs::write(
        assets_dir.join("icon.png"),
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR",
    )
    .expect("write icon.png");

    let backend = Arc::new(ProxyTestBackend::new(
        Vec::new(),
        HealthSnapshot::default(),
    ));
    backend.seed_cache(
        "cache://logo/ch_1",
        b"RIFF\x10\x00\x00\x00WEBPVP8 \x04\x00\x00\x00\x00\x00\x00\x00".to_vec(),
    );

    let srv = start_server(
        backend,
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            remote_dist: Some(dist_dir.clone()),
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
    )
    .await
    .expect("start server");
    let addr = srv.local_addr();

    // 1. Static `/`, `/sw.js`, `/assets/app.js`, `/assets/style.css` keep Cache-Control: no-cache + ETag + 304
    for path in ["/", "/sw.js", "/assets/app.js", "/assets/style.css"] {
        let (status, headers, body) = http_get_with_headers(addr, path, &[]).await;
        assert_eq!(status, 200, "path {path}");
        assert!(!body.is_empty(), "body for {path}");
        assert_eq!(
            header_val(&headers, "cache-control"),
            Some("no-cache"),
            "cache-control on {path}"
        );
        let etag = header_val(&headers, "etag")
            .expect("etag header present")
            .to_owned();
        assert!(etag.starts_with('"') && etag.ends_with('"'));

        // Exact If-None-Match -> 304
        let (status_304, headers_304, body_304) =
            http_get_with_headers(addr, path, &[("If-None-Match", &etag)]).await;
        assert_eq!(status_304, 304, "304 on {path}");
        assert!(body_304.is_empty(), "304 body must be empty on {path}");
        assert_eq!(header_val(&headers_304, "etag"), Some(etag.as_str()));
        assert_eq!(header_val(&headers_304, "cache-control"), Some("no-cache"));
    }

    // Weak + comma-separated If-None-Match on /assets/app.js
    let (_, app_headers, _) = http_get_with_headers(addr, "/assets/app.js", &[]).await;
    let app_etag = header_val(&app_headers, "etag").unwrap().to_owned();
    let multi_inm = format!("\"stale-tag\", W/{app_etag}");
    let (status_weak, headers_weak, body_weak) =
        http_get_with_headers(addr, "/assets/app.js", &[("If-None-Match", &multi_inm)]).await;
    assert_eq!(status_weak, 304);
    assert!(body_weak.is_empty());
    assert_eq!(header_val(&headers_weak, "cache-control"), Some("no-cache"));

    // Non-JS/CSS static asset gets public, max-age=3600 + ETag + 304
    let (png_status, png_headers, _) = http_get_with_headers(addr, "/assets/icon.png", &[]).await;
    assert_eq!(png_status, 200, "png headers: {png_headers:?}");
    assert_eq!(
        header_val(&png_headers, "cache-control"),
        Some("public, max-age=3600"),
        "png headers: {png_headers:?}"
    );
    let png_etag = header_val(&png_headers, "etag").unwrap().to_owned();
    let (png_304, _, png_304_body) =
        http_get_with_headers(addr, "/assets/icon.png", &[("If-None-Match", &png_etag)]).await;
    assert_eq!(png_304, 304);
    assert!(png_304_body.is_empty());

    // 2. `/cache/*` WebP hit & SVG fallback both emit public, max-age=3600 + ETag + 304
    for cache_path in ["/cache/logo/ch_1", "/cache/poster/uncached_card"] {
        let (st, hdrs, body) = http_get_with_headers(addr, cache_path, &[]).await;
        assert_eq!(st, 200, "cache path {cache_path}");
        assert!(!body.is_empty());
        assert_eq!(
            header_val(&hdrs, "cache-control"),
            Some("public, max-age=3600")
        );
        let etag = header_val(&hdrs, "etag").expect("cache ETag").to_owned();

        let (st_304, hdrs_304, body_304) =
            http_get_with_headers(addr, cache_path, &[("If-None-Match", &etag)]).await;
        assert_eq!(st_304, 304);
        assert!(body_304.is_empty());
        assert_eq!(header_val(&hdrs_304, "etag"), Some(etag.as_str()));
        assert_eq!(
            header_val(&hdrs_304, "cache-control"),
            Some("public, max-age=3600")
        );
    }

    srv.shutdown().await;
    let _ = std::fs::remove_dir_all(&dist_dir);
}

#[tokio::test]
async fn cache_img_proxy_ssrf_allowlist_caching_and_size_cap() {
    let backend = Arc::new(ProxyTestBackend::new(
        vec![
            "cdn.example.com".to_owned(),
            "*.media.example.org".to_owned(),
        ],
        HealthSnapshot::default(),
    ));
    let fetcher = Arc::new(MockImageFetcher::new());

    let png_bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR-png-data".to_vec();
    let jpeg_bytes = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F'];
    let webp_bytes = b"RIFF\x12\x00\x00\x00WEBPVP8 \x06\x00\x00\x00abcdef".to_vec();
    let unknown_bytes = b"NOT_AN_IMAGE_MAGIC".to_vec();
    let too_big_bytes = vec![0xAB; MAX_IMAGE_PROXY_BYTES + 1];

    fetcher.insert_ok("https://cdn.example.com/poster.png", png_bytes.clone());
    fetcher.insert_ok(
        "https://edge.media.example.org/cover.jpg",
        jpeg_bytes.clone(),
    );
    fetcher.insert_ok("https://img.example.net/thumb.webp", webp_bytes.clone());
    fetcher.insert_ok("https://cdn.example.com/raw.bin", unknown_bytes.clone());
    fetcher.insert_ok("https://cdn.example.com/huge.png", too_big_bytes);

    let ws_router = Router::new().route("/ws", get(ws_handler)).with_state(WsState {
        backend: Arc::clone(&backend) as Arc<dyn CoreBackend>,
        mirror_keys_to_ws: false,
    });
    let router = attach_http_routes_with_proxy(
        ws_router,
        HttpState {
            backend: Arc::clone(&backend) as Arc<dyn CoreBackend>,
            remote_dist: None,
        },
        vec!["img.example.net".to_owned()],
        Arc::clone(&fetcher) as Arc<dyn ImageFetcher>,
    );

    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .expect("bind test listener");
    let addr = listener.local_addr().expect("local addr");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    // 1. SSRF and invalid URL rejections (must never invoke upstream fetcher)
    let bad_cases = [
        ("/cache/img", 400),
        ("/cache/img?url=http%3A%2F%2Fcdn.example.com%2Fa.png", 400),
        ("/cache/img?url=https%3A%2F%2F127.0.0.1%2Fa.png", 403),
        (
            "/cache/img?url=https%3A%2F%2F169.254.169.254%2Flatest%2Fmeta-data",
            403,
        ),
        ("/cache/img?url=https%3A%2F%2F10.0.0.5%2Fa.png", 403),
        ("/cache/img?url=https%3A%2F%2F192.168.1.1%2Fa.png", 403),
        ("/cache/img?url=https%3A%2F%2Flocalhost%2Fa.png", 403),
        ("/cache/img?url=https%3A%2F%2F%5B%3A%3A1%5D%2Fa.png", 403),
        (
            "/cache/img?url=https%3A%2F%2Fcdn.example.com%40127.0.0.1%2Fa.png",
            400,
        ),
        (
            "/cache/img?url=https%3A%2F%2Fcdn.example.com%3A8443%2Fa.png",
            403,
        ),
        ("/cache/img?url=https%3A%2F%2Fevil.example.org%2Fa.png", 403),
    ];
    for (path, expected_status) in bad_cases {
        let (st, _, _) = http_get_with_headers(addr, path, &[]).await;
        assert_eq!(st, expected_status, "path {path}");
    }
    assert_eq!(fetcher.count(), 0, "SSRF cases must not fetch upstream");

    // 2. Allowlisted hit + CoreBackend caching (no second upstream fetch on repeat)
    let png_path = "/cache/img?url=https%3A%2F%2Fcdn.example.com%2Fposter.png";
    let (st1, hdrs1, body1) = http_get_with_headers(addr, png_path, &[]).await;
    assert_eq!(st1, 200);
    assert_eq!(body1, png_bytes);
    assert_eq!(header_val(&hdrs1, "content-type"), Some("image/png"));
    assert_eq!(
        header_val(&hdrs1, "cache-control"),
        Some("public, max-age=3600")
    );
    let png_etag = header_val(&hdrs1, "etag").expect("png ETag").to_owned();
    assert_eq!(fetcher.count(), 1);
    assert_eq!(backend.cache_len(), 1);

    // Repeat request serves from CoreBackend cache with 0 additional fetches
    let (st2, hdrs2, body2) = http_get_with_headers(addr, png_path, &[]).await;
    assert_eq!(st2, 200);
    assert_eq!(body2, png_bytes);
    assert_eq!(header_val(&hdrs2, "content-type"), Some("image/png"));
    assert_eq!(header_val(&hdrs2, "etag"), Some(png_etag.as_str()));
    assert_eq!(fetcher.count(), 1, "repeat request must hit CoreBackend cache");

    // Conditional If-None-Match on cached image -> 304 without upstream fetch
    let (st_304, hdrs_304, body_304) =
        http_get_with_headers(addr, png_path, &[("If-None-Match", &png_etag)]).await;
    assert_eq!(st_304, 304);
    assert!(body_304.is_empty());
    assert_eq!(header_val(&hdrs_304, "etag"), Some(png_etag.as_str()));
    assert_eq!(
        header_val(&hdrs_304, "cache-control"),
        Some("public, max-age=3600")
    );
    assert_eq!(fetcher.count(), 1);

    // 3. Wildcard subdomain, extra_allowlist, and magic-byte Content-Type detection
    let (st_jpg, hdrs_jpg, body_jpg) = http_get_with_headers(
        addr,
        "/cache/img?url=https%3A%2F%2Fedge.media.example.org%2Fcover.jpg",
        &[],
    )
    .await;
    assert_eq!(st_jpg, 200);
    assert_eq!(body_jpg, jpeg_bytes);
    assert_eq!(header_val(&hdrs_jpg, "content-type"), Some("image/jpeg"));

    let (st_webp, hdrs_webp, body_webp) = http_get_with_headers(
        addr,
        "/cache/img?url=https%3A%2F%2Fimg.example.net%2Fthumb.webp",
        &[],
    )
    .await;
    assert_eq!(st_webp, 200);
    assert_eq!(body_webp, webp_bytes);
    assert_eq!(header_val(&hdrs_webp, "content-type"), Some("image/webp"));

    let (st_bin, hdrs_bin, body_bin) = http_get_with_headers(
        addr,
        "/cache/img?url=https%3A%2F%2Fcdn.example.com%2Fraw.bin",
        &[],
    )
    .await;
    assert_eq!(st_bin, 200);
    assert_eq!(body_bin, unknown_bytes);
    assert_eq!(
        header_val(&hdrs_bin, "content-type"),
        Some("application/octet-stream")
    );

    // 4. 2 MB cap enforcement -> 413 Payload Too Large and NOT cached
    let cache_count_before = backend.cache_len();
    let (st_big, _, _) = http_get_with_headers(
        addr,
        "/cache/img?url=https%3A%2F%2Fcdn.example.com%2Fhuge.png",
        &[],
    )
    .await;
    assert_eq!(st_big, 413);
    assert_eq!(backend.cache_len(), cache_count_before);

    task.abort();
}

#[tokio::test]
async fn start_server_forwards_server_config_image_proxy_allowlist() {
    let backend = Arc::new(ProxyTestBackend::new(Vec::new(), HealthSnapshot::default()));
    let png_bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR-cfg-cached".to_vec();
    let cached_url = "https://cfg-only.example.net/banner.png";
    backend.seed_cache(&image_cache_key_for_url(cached_url), png_bytes.clone());

    let srv = start_server(
        Arc::clone(&backend) as Arc<dyn CoreBackend>,
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            remote_dist: None,
            playback_tick_interval: Duration::from_secs(60),
            image_proxy_allowlist: vec!["cfg-only.example.net".to_owned()],
            ..Default::default()
        },
    )
    .await
    .expect("start server");
    let addr = srv.local_addr();

    // Allowlisted via ServerConfig::image_proxy_allowlist passes validation and hits cache
    let (st_ok, hdrs_ok, body_ok) = http_get_with_headers(
        addr,
        "/cache/img?url=https%3A%2F%2Fcfg-only.example.net%2Fbanner.png",
        &[],
    )
    .await;
    assert_eq!(st_ok, 200);
    assert_eq!(body_ok, png_bytes);
    assert_eq!(header_val(&hdrs_ok, "content-type"), Some("image/png"));
    assert_eq!(
        header_val(&hdrs_ok, "cache-control"),
        Some("public, max-age=3600")
    );

    // Unlisted host still denied with 403
    let (st_denied, _, _) = http_get_with_headers(
        addr,
        "/cache/img?url=https%3A%2F%2Fnot-in-cfg.example.net%2Fbanner.png",
        &[],
    )
    .await;
    assert_eq!(st_denied, 403);

    srv.shutdown().await;
}

#[test]
fn parse_curl_http_response_separates_redirects_and_bodies() {
    let redir_raw = b"HTTP/1.1 302 Found\r\nLocation: https://127.0.0.1/secret.webp\r\nContent-Length: 0\r\n\r\n";
    assert_eq!(
        parse_curl_http_response(redir_raw).expect("parse 302"),
        ImageFetchOutcome::Redirect {
            location: "https://127.0.0.1/secret.webp".to_owned()
        }
    );

    let ok_raw = b"HTTP/1.1 200 Connection established\r\n\r\nHTTP/2 200\r\ncontent-type: image/webp\r\n\r\nRIFF\x04\x00\x00\x00WEBP";
    assert_eq!(
        parse_curl_http_response(ok_raw).expect("parse 200"),
        ImageFetchOutcome::Bytes(b"RIFF\x04\x00\x00\x00WEBP".to_vec())
    );

    let mut oversized = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
    oversized.resize(oversized.len() + MAX_IMAGE_PROXY_BYTES + 1, 0x55);
    assert_eq!(
        parse_curl_http_response(&oversized),
        Err(ImageFetchError::TooLarge)
    );
}

#[tokio::test]
async fn cache_img_proxy_validates_every_redirect_hop_against_ssrf_and_allowlist() {
    let backend = Arc::new(ProxyTestBackend::new(
        vec![
            "cdn.example.com".to_owned(),
            "*.media.example.org".to_owned(),
        ],
        HealthSnapshot::default(),
    ));
    let fetcher = Arc::new(MockImageFetcher::new());

    let webp_bytes = b"RIFF\x12\x00\x00\x00WEBPVP8 \x06\x00\x00\x00redir1".to_vec();
    let png_bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR-rel".to_vec();

    // SSRF / downgrade / unallowlisted redirects
    fetcher.insert_redirect(
        "https://cdn.example.com/to-loopback",
        "https://127.0.0.1/secret.webp",
    );
    fetcher.insert_redirect(
        "https://cdn.example.com/to-imds",
        "https://169.254.169.254/latest/meta-data",
    );
    fetcher.insert_redirect(
        "https://cdn.example.com/to-http",
        "http://cdn.example.com/plain.png",
    );
    fetcher.insert_redirect(
        "https://cdn.example.com/to-evil",
        "https://evil.example.org/steal.png",
    );

    // Valid allowlisted cross-host redirect
    fetcher.insert_redirect(
        "https://cdn.example.com/to-allowlisted",
        "https://edge.media.example.org/final.webp",
    );
    fetcher.insert_ok("https://edge.media.example.org/final.webp", webp_bytes.clone());

    // Valid relative redirect on same allowlisted host
    fetcher.insert_redirect("https://cdn.example.com/v1/old.png", "/v2/final.png");
    fetcher.insert_ok("https://cdn.example.com/v2/final.png", png_bytes.clone());

    // Excessive redirect loop (> 3 redirects)
    fetcher.insert_redirect("https://cdn.example.com/loop1", "https://cdn.example.com/loop2");
    fetcher.insert_redirect("https://cdn.example.com/loop2", "https://cdn.example.com/loop3");
    fetcher.insert_redirect("https://cdn.example.com/loop3", "https://cdn.example.com/loop4");
    fetcher.insert_redirect("https://cdn.example.com/loop4", "https://cdn.example.com/loop5");

    let ws_router = Router::new().route("/ws", get(ws_handler)).with_state(WsState {
        backend: Arc::clone(&backend) as Arc<dyn CoreBackend>,
        mirror_keys_to_ws: false,
    });
    let router = attach_http_routes_with_proxy(
        ws_router,
        HttpState {
            backend: Arc::clone(&backend) as Arc<dyn CoreBackend>,
            remote_dist: None,
        },
        Vec::new(),
        Arc::clone(&fetcher) as Arc<dyn ImageFetcher>,
    );

    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .expect("bind test listener");
    let addr = listener.local_addr().expect("local addr");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    for path in [
        "/cache/img?url=https%3A%2F%2Fcdn.example.com%2Fto-loopback",
        "/cache/img?url=https%3A%2F%2Fcdn.example.com%2Fto-imds",
        "/cache/img?url=https%3A%2F%2Fcdn.example.com%2Fto-http",
        "/cache/img?url=https%3A%2F%2Fcdn.example.com%2Fto-evil",
    ] {
        let (st, _, _) = http_get_with_headers(addr, path, &[]).await;
        assert_eq!(st, 403, "unsafe redirect must return 403 on {path}");
    }
    let seen = fetcher.seen_urls();
    assert!(
        !seen.iter().any(|u| u.contains("127.0.0.1") || u.contains("169.254.169.254") || u.contains("evil.example.org") || u.starts_with("http://")),
        "forbidden redirect targets must never be fetched: {seen:?}"
    );
    assert_eq!(backend.cache_len(), 0);

    // Allowlisted cross-host redirect succeeds and caches under original URL
    let count_before_ok = fetcher.count();
    let allow_path = "/cache/img?url=https%3A%2F%2Fcdn.example.com%2Fto-allowlisted";
    let (st_ok, hdrs_ok, body_ok) = http_get_with_headers(addr, allow_path, &[]).await;
    assert_eq!(st_ok, 200);
    assert_eq!(body_ok, webp_bytes);
    assert_eq!(header_val(&hdrs_ok, "content-type"), Some("image/webp"));
    assert_eq!(fetcher.count(), count_before_ok + 2);

    // Repeat request hits cache with zero upstream fetches
    let (st_cached, _, body_cached) = http_get_with_headers(addr, allow_path, &[]).await;
    assert_eq!(st_cached, 200);
    assert_eq!(body_cached, webp_bytes);
    assert_eq!(fetcher.count(), count_before_ok + 2);

    // Relative redirect on allowlisted host succeeds
    let (st_rel, hdrs_rel, body_rel) = http_get_with_headers(
        addr,
        "/cache/img?url=https%3A%2F%2Fcdn.example.com%2Fv1%2Fold.png",
        &[],
    )
    .await;
    assert_eq!(st_rel, 200);
    assert_eq!(body_rel, png_bytes);
    assert_eq!(header_val(&hdrs_rel, "content-type"), Some("image/png"));

    // >3 redirects rejected with 502
    let (st_loop, _, _) = http_get_with_headers(
        addr,
        "/cache/img?url=https%3A%2F%2Fcdn.example.com%2Floop1",
        &[],
    )
    .await;
    assert_eq!(st_loop, 502);

    task.abort();
}

#[tokio::test]
async fn health_endpoint_includes_extended_telemetry_and_ws_guards_send_text() {
    let backend = Arc::new(ProxyTestBackend::new(
        Vec::new(),
        HealthSnapshot {
            protocol_version: 1,
            cast_owner: CastOwner::Airplay,
            uptime_ms: Some(42_500),
            cache_entries: Some(17),
        },
    ));

    let srv = start_server(
        Arc::clone(&backend) as Arc<dyn CoreBackend>,
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            remote_dist: None,
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
    )
    .await
    .expect("start server");
    let addr = srv.local_addr();

    // 1. Populated HealthSnapshot
    let (st, _, body) = http_get_with_headers(addr, "/health", &[]).await;
    assert_eq!(st, 200);
    let json: serde_json::Value = serde_json::from_slice(&body).expect("parse health json");
    assert_eq!(json["status"], "ok");
    assert_eq!(json["protocolVersion"], 1);
    assert_eq!(json["castOwner"], "airplay");
    assert_eq!(json["uptimeMs"], 42_500);
    assert_eq!(json["cacheEntries"], 17);
    assert!(json["rssBytes"].is_u64());

    // 2. When optional fields are None, they are omitted cleanly
    *backend.health.lock().expect("health lock") = HealthSnapshot {
        protocol_version: 1,
        cast_owner: CastOwner::Shell,
        uptime_ms: None,
        cache_entries: None,
    };
    let (st2, _, body2) = http_get_with_headers(addr, "/health", &[]).await;
    assert_eq!(st2, 200);
    let json2: serde_json::Value = serde_json::from_slice(&body2).expect("parse health json 2");
    assert_eq!(json2["protocolVersion"], 1);
    assert_eq!(json2["castOwner"], "shell");
    assert!(json2.get("uptimeMs").is_none());
    assert!(json2.get("cacheEntries").is_none());

    // 3. WebSocket SEND_TEXT rejects >160 chars & secret patterns without forwarding or echoing
    let ws_url = format!("ws://{addr}/ws");
    let (mut ws, _) = connect_async(&ws_url).await.expect("connect ws");
    let _welcome = ws.next().await.expect("welcome").expect("welcome ok");

    let overlong = "a".repeat(161);
    ws.send(Message::Text(
        serde_json::json!({
            "type": "SEND_TEXT",
            "txId": 91,
            "text": overlong,
            "submit": false
        })
        .to_string()
        .into(),
    ))
    .await
    .expect("send overlong text");

    let err1: CoreEvent = serde_json::from_str(&ws.next().await.unwrap().unwrap().into_text().unwrap())
        .expect("parse error 1");
    assert!(matches!(
        err1,
        CoreEvent::CommandError {
            tx_id: 91,
            code: CommandErrorCode::InvalidCommand,
            ..
        }
    ));

    let secret = "AIzaSyDummyGoogleApiKey1234567890";
    ws.send(Message::Text(
        serde_json::json!({
            "type": "SEND_TEXT",
            "txId": 92,
            "text": secret,
            "submit": true
        })
        .to_string()
        .into(),
    ))
    .await
    .expect("send secret text");

    let err2_raw = ws.next().await.unwrap().unwrap().into_text().unwrap();
    assert!(
        !err2_raw.contains(secret),
        "error must never echo secret pattern"
    );
    let err2: CoreEvent = serde_json::from_str(&err2_raw).expect("parse error 2");
    assert!(matches!(
        err2,
        CoreEvent::CommandError {
            tx_id: 92,
            code: CommandErrorCode::InvalidCommand,
            ..
        }
    ));
    assert!(
        backend.commands_seen.lock().unwrap().is_empty(),
        "rejected SEND_TEXT must not reach backend"
    );

    // Valid SEND_TEXT forwards cleanly
    ws.send(Message::Text(
        serde_json::json!({
            "type": "SEND_TEXT",
            "txId": 93,
            "text": "nature documentary",
            "submit": true
        })
        .to_string()
        .into(),
    ))
    .await
    .expect("send valid text");

    let ok_ev: CoreEvent = serde_json::from_str(&ws.next().await.unwrap().unwrap().into_text().unwrap())
        .expect("parse text input");
    assert_eq!(
        ok_ev,
        CoreEvent::TextInput {
            tx_id: 93,
            text: "nature documentary".to_owned(),
            submit: true,
        }
    );

    srv.shutdown().await;
}

struct DelayedImageFetcher {
    fetch_count: AtomicUsize,
    delay: Duration,
    responses: Mutex<HashMap<String, Result<ImageFetchOutcome, ImageFetchError>>>,
}

impl DelayedImageFetcher {
    fn new(delay: Duration) -> Self {
        Self {
            fetch_count: AtomicUsize::new(0),
            delay,
            responses: Mutex::new(HashMap::new()),
        }
    }

    fn insert_ok(&self, url: &str, bytes: Vec<u8>) {
        self.responses
            .lock()
            .expect("responses lock")
            .insert(url.to_owned(), Ok(ImageFetchOutcome::Bytes(bytes)));
    }

    fn count(&self) -> usize {
        self.fetch_count.load(Ordering::SeqCst)
    }
}

impl ImageFetcher for DelayedImageFetcher {
    fn fetch(&self, url: &str) -> BoxFuture<'_, Result<ImageFetchOutcome, ImageFetchError>> {
        self.fetch_count.fetch_add(1, Ordering::SeqCst);
        let delay = self.delay;
        let res = self
            .responses
            .lock()
            .expect("responses lock")
            .get(url)
            .cloned()
            .unwrap_or_else(|| Err(ImageFetchError::Upstream("upstream 502".to_owned())));
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            res
        })
    }
}

#[tokio::test]
async fn tc2_tc7_image_proxy_singleflight_cloudflare_normalization_and_negative_cache() {
    let backend = Arc::new(ProxyTestBackend::new(
        vec!["cdn.example.com".to_owned()],
        HealthSnapshot {
            protocol_version: 1,
            cast_owner: CastOwner::Shell,
            uptime_ms: Some(10),
            cache_entries: Some(0),
        },
    ));
    let fetcher = Arc::new(DelayedImageFetcher::new(Duration::from_millis(60)));
    let clean_url = "https://cdn.example.com/posters/hero.png";
    let png_bytes = b"\x89PNG\r\n\x1a\nFAKEPNGDATA".to_vec();
    fetcher.insert_ok(clean_url, png_bytes.clone());

    let ws_router = Router::new().route(
        "/ws",
        get(ws_handler).with_state(WsState {
            backend: Arc::clone(&backend) as Arc<dyn CoreBackend>,
            mirror_keys_to_ws: false,
        }),
    );
    let app = attach_http_routes_with_proxy(
        ws_router,
        HttpState {
            backend: Arc::clone(&backend) as Arc<dyn CoreBackend>,
            remote_dist: None,
        },
        Vec::new(),
        Arc::clone(&fetcher) as Arc<dyn ImageFetcher>,
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server_task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // 1. TC-2 + TC-7: 6 concurrent requests (mixing raw URL and /cdn-cgi/image/ resize variants)
    //    must coalesce into exactly 1 upstream fetch and 1 cache key!
    let mut handles = Vec::new();
    for i in 0..6 {
        let raw_url = if i % 2 == 0 {
            format!("https://cdn.example.com/cdn-cgi/image/width={}/posters/hero.png", 160 + i * 20)
        } else {
            clean_url.to_owned()
        };
        let path = format!("/cache/img?url={raw_url}");
        handles.push(tokio::spawn(async move {
            http_get_with_headers(addr, &path, &[]).await
        }));
    }
    for h in handles {
        let (status, headers, body) = h.await.expect("join");
        assert_eq!(status, 200);
        assert_eq!(header_val(&headers, "content-type"), Some("image/png"));
        assert_eq!(body, png_bytes);
    }
    assert_eq!(
        fetcher.count(),
        1,
        "concurrent raw + /cdn-cgi/image/ requests must coalesce to exactly 1 upstream fetch"
    );
    assert_eq!(
        backend.cache_len(),
        1,
        "all variants must map to one normalized cache key"
    );

    // 2. TC-7: Failing upstream URL is negatively cached for 30s (no repeated upstream hammering)
    let broken_path = "/cache/img?url=https://cdn.example.com/posters/missing.png";
    let (s1, _, _) = http_get_with_headers(addr, broken_path, &[]).await;
    assert_eq!(s1, 502);
    let count_after_first_fail = fetcher.count();
    assert_eq!(count_after_first_fail, 2);

    let (s2, _, _) = http_get_with_headers(addr, broken_path, &[]).await;
    assert_eq!(s2, 502);
    assert_eq!(
        fetcher.count(),
        count_after_first_fail,
        "second request within 30s must hit negative cache with 0 upstream calls"
    );

    server_task.abort();
}

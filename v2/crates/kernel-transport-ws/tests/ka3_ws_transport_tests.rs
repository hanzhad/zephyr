//! Offline `[test-writer]` acceptance tests for Wave 1 slice `KA-3`
//! (`kernel-transport-ws`):
//! - `CatalogHttpPort` (decoupled from `kernel-router`) handling
//!   `GET /api/v1/catalog/*` with UTF-8 Cyrillic queries.
//! - `AssetHttpPort` handling `GET /api/v1/assets/{id}` serving cached bytes
//!   and rejecting path traversal (`../`, `%2e%2e`, encoded slashes).
//! - `WsServer` rejecting payloads `> 64 KiB` and protocol v2 frames, and
//!   pushing `CoreEvent` frames to multiple connected WebSocket clients.
//!
//! Expected public API surface in `kernel_transport_ws`:
//! - `pub struct HttpResponse { pub status: u16, pub content_type: String, pub body: Vec<u8> }`
//!   - `pub fn ok_json(body: impl Into<Vec<u8>>) -> Self`
//!   - `pub fn new(status: u16, content_type: impl Into<String>, body: impl Into<Vec<u8>>) -> Self`
//! - `pub trait CatalogHttpPort: Send + Sync`
//!   - `fn handle_catalog_get(&self, path: &str, query: &str) -> HttpResponse;`
//!   (where `query` is the percent-decoded UTF-8 query string without leading `?`)
//! - `pub trait AssetHttpPort: Send + Sync`
//!   - `fn get_asset(&self, id: &str) -> Option<(String, Vec<u8>)>;`
//!   (returns `Some((content_type, raw_bytes))` when cached)
//! - `#[derive(Default)] pub struct WsServerConfig`
//!   - `pub remote_html: Option<String>`
//!   - `pub on_message: Option<Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>>`
//!   - `pub catalog: Option<Arc<dyn CatalogHttpPort>>`
//!   - `pub assets: Option<Arc<dyn AssetHttpPort>>`
//! - `WsServer::bind_with_config(addr: &str, config: WsServerConfig) -> std::io::Result<Self>`
//! - `WsServer::broadcast_event(&self, event: &CoreEvent) -> Result<usize, FrameError>`

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use contracts::common::PlaybackGen;
use contracts::kernel::{
    CoreEvent, PlaybackPhase, PlaybackSnapshot, ToastKind, KERNEL_PROTOCOL_VERSION,
};
use kernel_transport_ws::{
    decode_command_frame, decode_event_frame, AssetHttpPort, CatalogHttpPort, FrameError,
    HttpResponse, WsServer, WsServerConfig, MAX_FRAME_BYTES,
};

const IO_TIMEOUT: Duration = Duration::from_secs(2);
const RFC6455_SAMPLE_KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";

struct FakeCatalogPort {
    calls: Mutex<Vec<(String, String)>>,
    response: HttpResponse,
}

impl FakeCatalogPort {
    fn new(response: HttpResponse) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            response,
        }
    }

    fn recorded_calls(&self) -> Vec<(String, String)> {
        self.calls.lock().expect("mutex not poisoned").clone()
    }
}

impl CatalogHttpPort for FakeCatalogPort {
    fn handle_catalog_get(&self, path: &str, query: &str) -> HttpResponse {
        self.calls
            .lock()
            .expect("mutex not poisoned")
            .push((path.to_string(), query.to_string()));
        self.response.clone()
    }
}

struct FakeAssetPort {
    items: HashMap<String, (String, Vec<u8>)>,
    calls: Mutex<Vec<String>>,
}

impl FakeAssetPort {
    fn new(items: HashMap<String, (String, Vec<u8>)>) -> Self {
        Self {
            items,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn recorded_calls(&self) -> Vec<String> {
        self.calls.lock().expect("mutex not poisoned").clone()
    }
}

impl AssetHttpPort for FakeAssetPort {
    fn get_asset(&self, id: &str) -> Option<(String, Vec<u8>)> {
        self.calls
            .lock()
            .expect("mutex not poisoned")
            .push(id.to_string());
        self.items.get(id).cloned()
    }
}

fn connect_loopback(addr: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT)
        .expect("loopback TCP connection to WsServer should succeed");
    stream
        .set_read_timeout(Some(IO_TIMEOUT))
        .expect("set_read_timeout should succeed");
    stream
        .set_write_timeout(Some(IO_TIMEOUT))
        .expect("set_write_timeout should succeed");
    stream
}

fn read_http_headers(stream: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        let n = stream
            .read(&mut byte)
            .expect("reading HTTP headers should succeed");
        assert!(n > 0, "unexpected EOF before end of HTTP headers");
        buf.push(byte[0]);
        assert!(
            buf.len() <= 16 * 1024,
            "HTTP response headers exceeded 16 KiB"
        );
    }
    String::from_utf8(buf).expect("HTTP response headers must be valid UTF-8")
}

fn find_header<'a>(headers: &'a str, target_name: &str) -> Option<&'a str> {
    let mut lines = headers.lines();
    lines.next();
    lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case(target_name) {
            Some(value.trim())
        } else {
            None
        }
    })
}

fn http_get_bytes(addr: SocketAddr, target: &str) -> (String, Vec<u8>) {
    let mut stream = connect_loopback(addr);
    let req = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .expect("writing HTTP GET request should succeed");
    stream.flush().expect("flushing HTTP GET request should succeed");

    let headers = read_http_headers(&mut stream);
    let body = if let Some(len_str) = find_header(&headers, "content-length") {
        let content_len: usize = len_str
            .parse()
            .expect("Content-Length header must be a valid integer");
        let mut body_buf = vec![0u8; content_len];
        stream
            .read_exact(&mut body_buf)
            .expect("reading full Content-Length body should succeed");
        body_buf
    } else {
        let mut body_buf = Vec::new();
        stream
            .read_to_end(&mut body_buf)
            .expect("reading HTTP response body to EOF should succeed");
        body_buf
    };
    (headers, body)
}

fn perform_ws_handshake(addr: SocketAddr) -> TcpStream {
    let mut stream = connect_loopback(addr);
    let req = format!(
        "GET /ws HTTP/1.1\r\n\
         Host: 127.0.0.1\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {RFC6455_SAMPLE_KEY}\r\n\
         Sec-WebSocket-Version: 13\r\n\
         \r\n"
    );
    stream
        .write_all(req.as_bytes())
        .expect("writing WebSocket upgrade request should succeed");
    stream.flush().expect("flushing upgrade request should succeed");
    let headers = read_http_headers(&mut stream);
    let status_line = headers.lines().next().unwrap_or_default();
    assert!(
        status_line.starts_with("HTTP/1.1 101 Switching Protocols"),
        "expected HTTP/1.1 101 Switching Protocols, got {status_line:?}"
    );
    stream
}

fn encode_masked_text_frame(payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(14 + payload.len());
    frame.push(0x81);
    if payload.len() < 126 {
        frame.push(0x80 | (payload.len() as u8));
    } else if payload.len() <= u16::MAX as usize {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    for (idx, b) in payload.iter().enumerate() {
        frame.push(b ^ mask[idx % 4]);
    }
    frame
}

fn read_ws_frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
    let mut hdr = [0u8; 2];
    stream
        .read_exact(&mut hdr)
        .expect("reading WebSocket frame header should succeed");
    assert_eq!(
        hdr[1] & 0x80,
        0,
        "server-to-client WebSocket frames must not be masked"
    );
    let payload_len = match hdr[1] & 0x7f {
        126 => {
            let mut ext = [0u8; 2];
            stream
                .read_exact(&mut ext)
                .expect("reading 16-bit extended payload length should succeed");
            u16::from_be_bytes(ext) as usize
        }
        127 => {
            let mut ext = [0u8; 8];
            stream
                .read_exact(&mut ext)
                .expect("reading 64-bit extended payload length should succeed");
            u64::from_be_bytes(ext) as usize
        }
        len => len as usize,
    };
    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        stream
            .read_exact(&mut payload)
            .expect("reading WebSocket frame payload should succeed");
    }
    (hdr[0], payload)
}

#[test]
fn catalog_http_port_handles_get_with_utf8_cyrillic_query() {
    let response_json = br#"{"items":[{"id":"m1","title":"\u0414\u044e\u043d\u0430"}]}"#.to_vec();
    let catalog = Arc::new(FakeCatalogPort::new(HttpResponse::ok_json(
        response_json.clone(),
    )));
    let server = WsServer::bind_with_config(
        "127.0.0.1:0",
        WsServerConfig {
            catalog: Some(catalog.clone()),
            ..WsServerConfig::default()
        },
    )
    .expect("WsServer::bind_with_config should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    let (headers, body) = http_get_bytes(
        addr,
        "/api/v1/catalog/search?q=%D0%94%D1%8E%D0%BD%D0%B0&category=%D0%A4%D1%96%D0%BB%D1%8C%D0%BC%D0%B8",
    );
    let status_line = headers.lines().next().unwrap_or_default();
    assert!(
        status_line.starts_with("HTTP/1.1 200 OK"),
        "expected 200 OK for catalog query, got {status_line:?}"
    );
    let content_type = find_header(&headers, "content-type").unwrap_or_default();
    assert!(
        content_type.starts_with("application/json"),
        "expected application/json Content-Type, got {content_type:?}"
    );
    assert_eq!(body, response_json);

    let calls = catalog.recorded_calls();
    assert_eq!(
        calls,
        vec![(
            "/api/v1/catalog/search".to_string(),
            "q=Дюна&category=Фільми".to_string(),
        )]
    );

    server.shutdown();
}

#[test]
fn catalog_endpoint_returns_404_when_port_is_absent() {
    let server = WsServer::bind("127.0.0.1:0").expect("WsServer::bind should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    let (headers, _) = http_get_bytes(addr, "/api/v1/catalog/search?q=test");
    let status_line = headers.lines().next().unwrap_or_default();
    assert!(
        status_line.starts_with("HTTP/1.1 404 Not Found"),
        "expected 404 Not Found when CatalogHttpPort is not configured, got {status_line:?}"
    );

    server.shutdown();
}

#[test]
fn assets_endpoint_serves_cached_bytes_and_returns_404_on_miss() {
    let png_bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x01];
    let mut items = HashMap::new();
    items.insert(
        "poster-42".to_string(),
        ("image/png".to_string(), png_bytes.clone()),
    );
    let assets = Arc::new(FakeAssetPort::new(items));

    let server = WsServer::bind_with_config(
        "127.0.0.1:0",
        WsServerConfig {
            assets: Some(assets.clone()),
            ..WsServerConfig::default()
        },
    )
    .expect("WsServer::bind_with_config should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    let (headers, body) = http_get_bytes(addr, "/api/v1/assets/poster-42");
    let status_line = headers.lines().next().unwrap_or_default();
    assert!(
        status_line.starts_with("HTTP/1.1 200 OK"),
        "expected 200 OK for cached asset, got {status_line:?}"
    );
    assert_eq!(
        find_header(&headers, "content-type"),
        Some("image/png"),
        "asset response must preserve Content-Type"
    );
    assert_eq!(body, png_bytes);

    let (miss_headers, _) = http_get_bytes(addr, "/api/v1/assets/missing-id");
    let miss_status = miss_headers.lines().next().unwrap_or_default();
    assert!(
        miss_status.starts_with("HTTP/1.1 404 Not Found"),
        "expected 404 Not Found for missing asset, got {miss_status:?}"
    );

    assert_eq!(
        assets.recorded_calls(),
        vec!["poster-42".to_string(), "missing-id".to_string()]
    );

    server.shutdown();
}

#[test]
fn assets_endpoint_rejects_path_traversal_without_calling_port() {
    let assets = Arc::new(FakeAssetPort::new(HashMap::new()));
    let server = WsServer::bind_with_config(
        "127.0.0.1:0",
        WsServerConfig {
            assets: Some(assets.clone()),
            ..WsServerConfig::default()
        },
    )
    .expect("WsServer::bind_with_config should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    for bad_path in [
        "/api/v1/assets/../secrets",
        "/api/v1/assets/%2e%2e/secrets",
        "/api/v1/assets/%2E%2E%2Fetc%2Fpasswd",
        "/api/v1/assets/foo/../bar",
        "/api/v1/assets/foo%2fbar",
    ] {
        let (headers, _) = http_get_bytes(addr, bad_path);
        let status_line = headers.lines().next().unwrap_or_default();
        assert!(
            status_line.starts_with("HTTP/1.1 400 ") || status_line.starts_with("HTTP/1.1 403 "),
            "expected 400 or 403 for traversal path {bad_path:?}, got {status_line:?}"
        );
    }

    assert!(
        assets.recorded_calls().is_empty(),
        "AssetHttpPort must not be called on path traversal attempts, got {:?}",
        assets.recorded_calls()
    );

    server.shutdown();
}

#[test]
fn ws_server_rejects_payload_over_64_kib() {
    let server = WsServer::bind_with_config("127.0.0.1:0", WsServerConfig::default())
        .expect("WsServer::bind_with_config should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");
    let mut stream = perform_ws_handshake(addr);

    let oversized = vec![b'x'; MAX_FRAME_BYTES + 1];
    stream
        .write_all(&encode_masked_text_frame(&oversized, [1, 2, 3, 4]))
        .expect("writing oversized frame should succeed");
    stream.flush().expect("flushing oversized frame should succeed");

    let (first_byte, _) = read_ws_frame(&mut stream);
    assert_eq!(
        first_byte, 0x88,
        "expected Close frame (0x88) for payload > 64 KiB, got {first_byte:#04x}"
    );

    server.shutdown();
}

#[test]
fn ws_server_rejects_protocol_v2_frames() {
    let v2_raw = r#"{"protocol":{"version":2},"payload":{"Resync":{"since_rev":1}}}"#;
    let expected = FrameError::VersionMismatch {
        expected: KERNEL_PROTOCOL_VERSION,
        actual: 2,
    };
    assert_eq!(decode_command_frame(v2_raw), Err(expected.clone()));
    assert_eq!(decode_event_frame(v2_raw), Err(expected));

    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_cb = Arc::clone(&seen);
    let server = WsServer::bind_with_config(
        "127.0.0.1:0",
        WsServerConfig {
            on_message: Some(Arc::new(move |msg: &str| {
                seen_cb
                    .lock()
                    .expect("mutex not poisoned")
                    .push(msg.to_string());
                vec![format!("echo:{msg}")]
            })),
            ..WsServerConfig::default()
        },
    )
    .expect("WsServer::bind_with_config should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");
    let mut stream = perform_ws_handshake(addr);

    stream
        .write_all(&encode_masked_text_frame(v2_raw.as_bytes(), [9, 8, 7, 6]))
        .expect("writing protocol v2 frame should succeed");
    stream.flush().expect("flushing protocol v2 frame should succeed");

    let (first_byte, _) = read_ws_frame(&mut stream);
    assert_eq!(
        first_byte, 0x88,
        "expected Close frame (0x88) for protocol v2 frame, got {first_byte:#04x}"
    );
    assert!(
        seen.lock().expect("mutex not poisoned").is_empty(),
        "protocol v2 frame must be rejected before invoking on_message"
    );

    server.shutdown();
}

#[test]
fn ws_server_broadcast_event_pushes_core_event_to_connected_clients() {
    let server = WsServer::bind_with_config("127.0.0.1:0", WsServerConfig::default())
        .expect("WsServer::bind_with_config should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    let event = CoreEvent::PlaybackState {
        state_rev: 5,
        snapshot: PlaybackSnapshot {
            phase: PlaybackPhase::Buffering,
            gen: PlaybackGen(2),
            media_id: Some("movie:1".to_string()),
            position_sec: 12,
        },
    };

    assert_eq!(
        server.broadcast_event(&event),
        Ok(0),
        "broadcast_event with zero connected clients should return Ok(0)"
    );

    let mut client_a = perform_ws_handshake(addr);
    let mut client_b = perform_ws_handshake(addr);

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut delivered = 0usize;
    while Instant::now() < deadline {
        delivered = server
            .broadcast_event(&event)
            .expect("broadcast_event should succeed for valid v1 event");
        if delivered == 2 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(delivered, 2, "expected event to be pushed to both WS clients");

    for (name, client) in [("client_a", &mut client_a), ("client_b", &mut client_b)] {
        let (first_byte, payload) = read_ws_frame(client);
        assert_eq!(
            first_byte, 0x81,
            "expected text frame (0x81) for {name}, got {first_byte:#04x}"
        );
        let text = String::from_utf8(payload).expect("pushed event frame must be valid UTF-8");
        let decoded = decode_event_frame(&text).expect("pushed event frame must decode as v1");
        assert_eq!(decoded, event, "decoded CoreEvent mismatch for {name}");
    }

    server.shutdown();
}

#[test]
fn ws_server_broadcast_event_rejects_oversized_event() {
    let server = WsServer::bind_with_config("127.0.0.1:0", WsServerConfig::default())
        .expect("WsServer::bind_with_config should succeed");
    let oversized = CoreEvent::Toast {
        kind: ToastKind::Info,
        message: "m".repeat(MAX_FRAME_BYTES + 1),
    };
    let err = server
        .broadcast_event(&oversized)
        .expect_err("oversized broadcast_event must fail");
    assert!(
        matches!(err, FrameError::PayloadTooLarge { actual, max } if actual > max && max == MAX_FRAME_BYTES),
        "unexpected error: {err:?}"
    );
    server.shutdown();
}

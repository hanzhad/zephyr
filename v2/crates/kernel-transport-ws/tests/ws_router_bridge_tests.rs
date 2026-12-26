//! Offline acceptance tests for `WsServer::bind_with_handler` router bridge.
//!
//! Expected public API surface in `kernel_transport_ws`:
//! - `WsServer::bind_with_handler(addr: &str, remote_html: String, on_message: Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>) -> std::io::Result<Self>`
//! - Existing `WsServer::bind(addr: &str) -> std::io::Result<Self>` remains unchanged.
//!
//! Expected behavior:
//! - `GET /` and `GET /index.html` return `HTTP/1.1 200 OK`,
//!   `Content-Type: text/html; charset=utf-8`, and the exact `remote_html` body.
//! - `GET /health` continues to return `HTTP/1.1 200 OK` JSON.
//! - Masked RFC 6455 client text frames invoke `on_message` and send back each
//!   returned response text frame instead of echoing the raw input.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kernel_transport_ws::WsServer;

const IO_TIMEOUT: Duration = Duration::from_secs(2);
const RFC6455_SAMPLE_KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
const SAMPLE_REMOTE_HTML: &str =
    "<!doctype html><html><head><title>Zephyr Remote</title></head><body><h1>Remote</h1></body></html>";

type MessageHandler = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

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

fn read_http_response(stream: &mut TcpStream) -> (String, String) {
    let headers = read_http_headers(stream);
    let body = if let Some(len_str) = find_header(&headers, "content-length") {
        let content_len: usize = len_str
            .parse()
            .expect("Content-Length header must be a valid integer");
        let mut body_buf = vec![0u8; content_len];
        stream
            .read_exact(&mut body_buf)
            .expect("reading full Content-Length body should succeed");
        String::from_utf8(body_buf).expect("HTTP response body must be valid UTF-8")
    } else {
        let mut body_buf = Vec::new();
        stream
            .read_to_end(&mut body_buf)
            .expect("reading HTTP response body to EOF should succeed");
        String::from_utf8(body_buf).expect("HTTP response body must be valid UTF-8")
    };
    (headers, body)
}

fn http_get(addr: SocketAddr, path: &str) -> (String, String) {
    let mut stream = connect_loopback(addr);
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .expect("writing HTTP GET request should succeed");
    stream.flush().expect("flushing HTTP GET request should succeed");
    read_http_response(&mut stream)
}

fn perform_ws_handshake(stream: &mut TcpStream, key: &str) -> String {
    let req = format!(
        "GET /ws HTTP/1.1\r\n\
         Host: 127.0.0.1\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {key}\r\n\
         Sec-WebSocket-Version: 13\r\n\
         \r\n"
    );
    stream
        .write_all(req.as_bytes())
        .expect("writing WebSocket upgrade request should succeed");
    stream.flush().expect("flushing upgrade request should succeed");
    read_http_headers(stream)
}

fn encode_masked_text_frame(payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    assert!(
        payload.len() < 126,
        "test helper supports short frames (< 126 bytes)"
    );
    let mut frame = Vec::with_capacity(6 + payload.len());
    frame.push(0x81);
    frame.push(0x80 | (payload.len() as u8));
    frame.extend_from_slice(&mask);
    for (idx, b) in payload.iter().enumerate() {
        frame.push(b ^ mask[idx % 4]);
    }
    frame
}

fn read_unmasked_text_frame(stream: &mut TcpStream) -> Vec<u8> {
    let mut hdr = [0u8; 2];
    stream
        .read_exact(&mut hdr)
        .expect("reading WebSocket frame header should succeed");
    assert_eq!(
        hdr[0], 0x81,
        "expected FIN text frame (0x81), got {:#04x}",
        hdr[0]
    );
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
        len => len as usize,
    };
    let mut payload = vec![0u8; payload_len];
    stream
        .read_exact(&mut payload)
        .expect("reading WebSocket frame payload should succeed");
    payload
}

#[test]
fn bind_with_handler_serves_remote_html_on_root_and_index() {
    let on_message: MessageHandler = Arc::new(|_msg: &str| Vec::new());
    let server = WsServer::bind_with_handler(
        "127.0.0.1:0",
        SAMPLE_REMOTE_HTML.to_string(),
        on_message,
    )
    .expect("WsServer::bind_with_handler should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    for path in ["/", "/index.html"] {
        let (headers, body) = http_get(addr, path);
        let status_line = headers.lines().next().unwrap_or_default();
        assert!(
            status_line.starts_with("HTTP/1.1 200 OK"),
            "expected HTTP/1.1 200 OK for GET {path}, got {status_line:?}"
        );
        let content_type = find_header(&headers, "content-type")
            .expect("HTML response must include Content-Type header");
        assert_eq!(
            content_type, "text/html; charset=utf-8",
            "expected text/html; charset=utf-8 for GET {path}, got {content_type:?}"
        );
        assert_eq!(
            body, SAMPLE_REMOTE_HTML,
            "GET {path} body must match remote_html exactly"
        );
    }

    server.shutdown();
}

#[test]
fn bind_with_handler_keeps_health_endpoint_returning_200_ok_json() {
    let on_message: MessageHandler = Arc::new(|_msg: &str| Vec::new());
    let server = WsServer::bind_with_handler(
        "127.0.0.1:0",
        SAMPLE_REMOTE_HTML.to_string(),
        on_message,
    )
    .expect("WsServer::bind_with_handler should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    let (headers, body) = http_get(addr, "/health");
    let status_line = headers.lines().next().unwrap_or_default();
    assert!(
        status_line.starts_with("HTTP/1.1 200 OK"),
        "expected HTTP/1.1 200 OK for GET /health, got {status_line:?}"
    );
    let compact: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        compact.contains(r#""ok":true"#) || compact.contains(r#""status":"ok""#),
        "expected /health JSON body to contain \"ok\":true or \"status\":\"ok\", got {body:?}"
    );
    let parsed: serde_json::Value =
        serde_json::from_str(&body).expect("/health response body must be valid JSON");
    assert!(
        parsed.is_object(),
        "/health response JSON must be an object, got {parsed:?}"
    );

    server.shutdown();
}

#[test]
fn bind_with_handler_routes_masked_text_frame_through_on_message() {
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    let on_message: MessageHandler = Arc::new(move |msg: &str| {
        seen_cb.lock().expect("mutex not poisoned").push(msg.to_string());
        vec![format!("ack:{msg}"), format!("state:updated:{msg}")]
    });

    let server = WsServer::bind_with_handler(
        "127.0.0.1:0",
        SAMPLE_REMOTE_HTML.to_string(),
        on_message,
    )
    .expect("WsServer::bind_with_handler should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    let mut stream = connect_loopback(addr);
    let headers = perform_ws_handshake(&mut stream, RFC6455_SAMPLE_KEY);
    let status_line = headers.lines().next().unwrap_or_default();
    assert!(
        status_line.starts_with("HTTP/1.1 101 Switching Protocols"),
        "handshake must succeed before frame exchange, got {status_line:?}"
    );

    for (msg, mask) in [
        ("cmd:ping", [0x37, 0xfa, 0x21, 0x3d]),
        ("cmd:play", [0x12, 0x34, 0x56, 0x78]),
    ] {
        let frame = encode_masked_text_frame(msg.as_bytes(), mask);
        stream
            .write_all(&frame)
            .expect("writing masked client text frame should succeed");
        stream.flush().expect("flushing text frame should succeed");

        let first = String::from_utf8(read_unmasked_text_frame(&mut stream))
            .expect("first response frame must be valid UTF-8");
        let second = String::from_utf8(read_unmasked_text_frame(&mut stream))
            .expect("second response frame must be valid UTF-8");

        assert_ne!(first, msg, "server must not echo raw client input");
        assert_ne!(second, msg, "server must not echo raw client input");
        assert_eq!(first, format!("ack:{msg}"));
        assert_eq!(second, format!("state:updated:{msg}"));
    }

    let recorded = seen.lock().expect("mutex not poisoned").clone();
    assert_eq!(recorded, vec!["cmd:ping".to_string(), "cmd:play".to_string()]);

    server.shutdown();
}

#[test]
fn bind_with_handler_does_not_echo_when_on_message_returns_empty() {
    let on_message: MessageHandler = Arc::new(|msg: &str| {
        if msg == "quiet" {
            Vec::new()
        } else {
            vec![format!("reply:{msg}")]
        }
    });

    let server = WsServer::bind_with_handler(
        "127.0.0.1:0",
        SAMPLE_REMOTE_HTML.to_string(),
        on_message,
    )
    .expect("WsServer::bind_with_handler should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    let mut stream = connect_loopback(addr);
    let headers = perform_ws_handshake(&mut stream, RFC6455_SAMPLE_KEY);
    let status_line = headers.lines().next().unwrap_or_default();
    assert!(
        status_line.starts_with("HTTP/1.1 101 Switching Protocols"),
        "handshake must succeed before frame exchange, got {status_line:?}"
    );

    stream
        .write_all(&encode_masked_text_frame(b"quiet", [1, 2, 3, 4]))
        .expect("writing quiet frame should succeed");
    stream
        .write_all(&encode_masked_text_frame(b"after", [5, 6, 7, 8]))
        .expect("writing after frame should succeed");
    stream.flush().expect("flushing frames should succeed");

    let next_frame = String::from_utf8(read_unmasked_text_frame(&mut stream))
        .expect("response frame must be valid UTF-8");
    assert_eq!(
        next_frame, "reply:after",
        "empty handler return must not emit an echo frame"
    );

    server.shutdown();
}

#[test]
fn legacy_bind_still_compiles_and_echoes_unchanged() {
    let server = WsServer::bind("127.0.0.1:0").expect("WsServer::bind should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    let (health_headers, health_body) = http_get(addr, "/health");
    let health_status = health_headers.lines().next().unwrap_or_default();
    assert!(
        health_status.starts_with("HTTP/1.1 200 OK"),
        "expected HTTP/1.1 200 OK for GET /health, got {health_status:?}"
    );
    let parsed: serde_json::Value =
        serde_json::from_str(&health_body).expect("/health response body must be valid JSON");
    assert!(parsed.is_object());

    let mut stream = connect_loopback(addr);
    let ws_headers = perform_ws_handshake(&mut stream, RFC6455_SAMPLE_KEY);
    let ws_status = ws_headers.lines().next().unwrap_or_default();
    assert!(
        ws_status.starts_with("HTTP/1.1 101 Switching Protocols"),
        "handshake must succeed before echo exchange, got {ws_status:?}"
    );

    let msg = b"legacy-echo";
    stream
        .write_all(&encode_masked_text_frame(msg, [0xde, 0xad, 0xbe, 0xef]))
        .expect("writing masked client text frame should succeed");
    stream.flush().expect("flushing text frame should succeed");

    let echoed = read_unmasked_text_frame(&mut stream);
    assert_eq!(echoed.as_slice(), msg);

    server.shutdown();
}

//! Offline acceptance tests for `kernel-transport-ws` pure-`std` HTTP/WebSocket server.
//!
//! Expected public API surface in `kernel_transport_ws`:
//! - `pub struct WsServer`
//!   - `pub fn bind(addr: &str) -> std::io::Result<Self>`
//!   - `pub fn local_addr(&self) -> std::io::Result<std::net::SocketAddr>`
//!   - `pub fn shutdown(self)`
//!
//! Expected behavior:
//! - `GET /health` responds with `HTTP/1.1 200 OK` and a JSON body containing
//!   `"ok":true` or `"status":"ok"`.
//! - HTTP WebSocket upgrade requests respond with `HTTP/1.1 101 Switching Protocols`
//!   and the RFC 6455 `Sec-WebSocket-Accept` header computed from `Sec-WebSocket-Key`.
//! - Masked RFC 6455 client text frames are received and echoed back as unmasked
//!   server text frames on the same connection.
//! - `shutdown(self)` stops the accept loop and closes the listening socket cleanly.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use kernel_transport_ws::WsServer;

const IO_TIMEOUT: Duration = Duration::from_secs(2);
const RFC6455_SAMPLE_KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
const RFC6455_EXPECTED_ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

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
    frame.push(0x81); // FIN=1, opcode=Text(0x1)
    frame.push(0x80 | (payload.len() as u8)); // MASK=1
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
fn health_endpoint_returns_200_ok_json() {
    let server = WsServer::bind("127.0.0.1:0").expect("WsServer::bind should succeed");
    let addr = server
        .local_addr()
        .expect("local_addr should return bound socket address");
    assert_eq!(addr.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert_ne!(addr.port(), 0);

    let mut stream = connect_loopback(addr);
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .expect("writing GET /health should succeed");
    stream.flush().expect("flushing GET /health should succeed");

    let (headers, body) = read_http_response(&mut stream);
    let status_line = headers.lines().next().unwrap_or_default();
    assert!(
        status_line.starts_with("HTTP/1.1 200 OK"),
        "expected HTTP/1.1 200 OK, got {status_line:?}"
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
fn rfc6455_upgrade_handshake_returns_expected_accept_header() {
    let server = WsServer::bind("127.0.0.1:0").expect("WsServer::bind should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    let mut stream = connect_loopback(addr);
    let headers = perform_ws_handshake(&mut stream, RFC6455_SAMPLE_KEY);

    let status_line = headers.lines().next().unwrap_or_default();
    assert!(
        status_line.starts_with("HTTP/1.1 101 Switching Protocols"),
        "expected HTTP/1.1 101 Switching Protocols, got {status_line:?}"
    );

    let accept = find_header(&headers, "sec-websocket-accept")
        .expect("101 response must include Sec-WebSocket-Accept header");
    assert_eq!(accept, RFC6455_EXPECTED_ACCEPT);

    server.shutdown();
}

#[test]
fn masked_client_text_frame_is_received_and_echoed() {
    let server = WsServer::bind("127.0.0.1:0").expect("WsServer::bind should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    let mut stream = connect_loopback(addr);
    let headers = perform_ws_handshake(&mut stream, RFC6455_SAMPLE_KEY);
    let status_line = headers.lines().next().unwrap_or_default();
    assert!(
        status_line.starts_with("HTTP/1.1 101 Switching Protocols"),
        "handshake must succeed before frame exchange, got {status_line:?}"
    );

    for (msg, mask) in [
        (b"hello zephyr".as_slice(), [0x37, 0xfa, 0x21, 0x3d]),
        (b"second-frame".as_slice(), [0x12, 0x34, 0x56, 0x78]),
    ] {
        let frame = encode_masked_text_frame(msg, mask);
        stream
            .write_all(&frame)
            .expect("writing masked client text frame should succeed");
        stream.flush().expect("flushing text frame should succeed");

        let echoed = read_unmasked_text_frame(&mut stream);
        assert_eq!(
            echoed.as_slice(),
            msg,
            "server should echo masked client text frame payload unchanged"
        );
    }

    server.shutdown();
}

#[test]
fn shutdown_stops_server_cleanly() {
    let server = WsServer::bind("127.0.0.1:0").expect("WsServer::bind should succeed");
    let addr = server.local_addr().expect("local_addr should succeed");

    {
        let mut stream = connect_loopback(addr);
        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .expect("writing GET /health before shutdown should succeed");
        let (headers, _) = read_http_response(&mut stream);
        let status_line = headers.lines().next().unwrap_or_default();
        assert!(
            status_line.starts_with("HTTP/1.1 200 OK"),
            "expected server to respond 200 OK before shutdown, got {status_line:?}"
        );
    }

    server.shutdown();

    let connect_after_shutdown = TcpStream::connect_timeout(&addr, Duration::from_millis(500));
    assert!(
        connect_after_shutdown.is_err(),
        "expected TCP connection to fail after WsServer::shutdown()"
    );
}

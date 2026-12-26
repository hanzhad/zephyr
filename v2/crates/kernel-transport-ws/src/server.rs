//! Pure-`std` HTTP/WebSocket server implementing RFC 6455 handshake,
//! optional HTML serving and message routing, masked text frame echo,
//! `GET /health`, and clean shutdown.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::MAX_FRAME_BYTES;

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_HEADER_BYTES: usize = 16 * 1024;
const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(10);
const CLIENT_READ_TIMEOUT: Duration = Duration::from_millis(100);
const CLIENT_WRITE_TIMEOUT: Duration = Duration::from_secs(2);

type MessageHandler = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

struct ServerConfig {
    remote_html: Option<Arc<str>>,
    on_message: Option<MessageHandler>,
}

/// Minimal pure-`std` HTTP and RFC 6455 WebSocket server.
pub struct WsServer {
    local_addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl WsServer {
    /// Binds a TCP listener on `addr` and starts the background accept loop.
    pub fn bind(addr: &str) -> io::Result<Self> {
        Self::bind_internal(addr, None, None)
    }

    /// Binds a TCP listener on `addr`, serves `remote_html` on `GET /` and
    /// `GET /index.html`, and routes WebSocket text frames through `on_message`.
    pub fn bind_with_handler(
        addr: &str,
        remote_html: String,
        on_message: Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>,
    ) -> io::Result<Self> {
        Self::bind_internal(addr, Some(Arc::from(remote_html)), Some(on_message))
    }

    fn bind_internal(
        addr: &str,
        remote_html: Option<Arc<str>>,
        on_message: Option<MessageHandler>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        let local_addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_flag = Arc::clone(&shutdown);
        let config = Arc::new(ServerConfig {
            remote_html,
            on_message,
        });

        let accept_thread = thread::spawn(move || {
            let mut workers: Vec<JoinHandle<()>> = Vec::new();
            while !shutdown_flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        let worker_shutdown = Arc::clone(&shutdown_flag);
                        let worker_config = Arc::clone(&config);
                        workers.retain(|h| !h.is_finished());
                        workers.push(thread::spawn(move || {
                            let _ = handle_connection(stream, worker_shutdown, worker_config);
                        }));
                    }
                    Err(ref err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(ACCEPT_POLL_INTERVAL);
                    }
                    Err(_) => break,
                }
            }
            drop(listener);
            for handle in workers {
                let _ = handle.join();
            }
        });

        Ok(Self {
            local_addr,
            shutdown,
            accept_thread: Some(accept_thread),
        })
    }

    /// Returns the local socket address the server is bound to.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.local_addr)
    }

    /// Signals the accept loop and active connections to stop and waits for exit.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WsServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_connection(
    mut stream: TcpStream,
    shutdown: Arc<AtomicBool>,
    config: Arc<ServerConfig>,
) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(CLIENT_READ_TIMEOUT))?;
    stream.set_write_timeout(Some(CLIENT_WRITE_TIMEOUT))?;

    let raw_headers = match read_http_headers(&mut stream, &shutdown)? {
        Some(headers) => headers,
        None => return Ok(()),
    };

    let request_line = raw_headers.lines().next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();

    if method != "GET" {
        return write_simple_response(&mut stream, "405 Method Not Allowed", "");
    }

    if path == "/health" {
        let body = r#"{"ok":true,"status":"ok"}"#;
        return write_simple_response(&mut stream, "200 OK", body);
    }

    if is_websocket_upgrade(&raw_headers) {
        let Some(key) = find_header(&raw_headers, "sec-websocket-key") else {
            return write_simple_response(&mut stream, "400 Bad Request", "");
        };
        let accept = compute_ws_accept(key);
        let response = format!(
            "HTTP/1.1 101 Switching Protocols\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Accept: {accept}\r\n\
             \r\n"
        );
        stream.write_all(response.as_bytes())?;
        stream.flush()?;
        return run_ws_loop(&mut stream, &shutdown, config.on_message.as_deref());
    }

    if path == "/" || path == "/index.html" {
        if let Some(ref html) = config.remote_html {
            return write_response(&mut stream, "200 OK", "text/html; charset=utf-8", html);
        }
    }

    write_simple_response(&mut stream, "404 Not Found", "")
}

fn write_simple_response(stream: &mut TcpStream, status: &str, body: &str) -> io::Result<()> {
    let content_type = if body.is_empty() {
        "text/plain"
    } else {
        "application/json"
    };
    write_response(stream, status, content_type, body)
}

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> io::Result<()> {
    let response = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         \r\n\
         {body}",
        body.len()
    );
    stream.write_all(response.as_bytes())?;
    stream.flush()
}

fn read_http_headers(stream: &mut TcpStream, shutdown: &AtomicBool) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        if shutdown.load(Ordering::Acquire) {
            return Ok(None);
        }
        match stream.read(&mut byte) {
            Ok(0) => return Ok(None),
            Ok(_) => {
                buf.push(byte[0]);
                if buf.len() > MAX_HEADER_BYTES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "HTTP headers exceeded limit",
                    ));
                }
            }
            Err(ref err)
                if err.kind() == io::ErrorKind::WouldBlock
                    || err.kind() == io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(err) => return Err(err),
        }
    }
    let text = String::from_utf8(buf)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid UTF-8 headers"))?;
    Ok(Some(text))
}

fn find_header<'a>(headers: &'a str, target_name: &str) -> Option<&'a str> {
    headers.lines().skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case(target_name) {
            Some(value.trim())
        } else {
            None
        }
    })
}

fn is_websocket_upgrade(headers: &str) -> bool {
    let upgrade_ws =
        find_header(headers, "upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let conn_upgrade = find_header(headers, "connection")
        .is_some_and(|v| v.split(',').any(|tok| tok.trim().eq_ignore_ascii_case("upgrade")));
    upgrade_ws && conn_upgrade
}

fn read_exact_or_shutdown(
    stream: &mut TcpStream,
    buf: &mut [u8],
    shutdown: &AtomicBool,
) -> io::Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        if shutdown.load(Ordering::Acquire) {
            return Ok(false);
        }
        match stream.read(&mut buf[filled..]) {
            Ok(0) => return Ok(false),
            Ok(n) => filled += n,
            Err(ref err)
                if err.kind() == io::ErrorKind::WouldBlock
                    || err.kind() == io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(err) => return Err(err),
        }
    }
    Ok(true)
}

fn handle_text_message(
    stream: &mut TcpStream,
    payload: &[u8],
    on_message: Option<&(dyn Fn(&str) -> Vec<String> + Send + Sync)>,
) -> io::Result<()> {
    let Some(handler) = on_message else {
        return write_unmasked_frame(stream, 0x1, payload);
    };
    let Ok(text) = std::str::from_utf8(payload) else {
        let _ = write_unmasked_frame(stream, 0x8, &[]);
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid UTF-8 WebSocket text frame",
        ));
    };
    for reply in handler(text) {
        write_unmasked_frame(stream, 0x1, reply.as_bytes())?;
    }
    Ok(())
}

fn run_ws_loop(
    stream: &mut TcpStream,
    shutdown: &AtomicBool,
    on_message: Option<&(dyn Fn(&str) -> Vec<String> + Send + Sync)>,
) -> io::Result<()> {
    let mut fragmented_text: Option<Vec<u8>> = None;
    while !shutdown.load(Ordering::Acquire) {
        let mut hdr = [0u8; 2];
        if !read_exact_or_shutdown(stream, &mut hdr, shutdown)? {
            break;
        }
        let fin = (hdr[0] & 0x80) != 0;
        let opcode = hdr[0] & 0x0f;
        let masked = (hdr[1] & 0x80) != 0;
        let len_code = hdr[1] & 0x7f;

        if !fin && opcode >= 0x8 {
            let _ = write_unmasked_frame(stream, 0x8, &[]);
            break;
        }

        let payload_len = match len_code {
            126 => {
                let mut ext = [0u8; 2];
                if !read_exact_or_shutdown(stream, &mut ext, shutdown)? {
                    break;
                }
                u16::from_be_bytes(ext) as usize
            }
            127 => {
                let mut ext = [0u8; 8];
                if !read_exact_or_shutdown(stream, &mut ext, shutdown)? {
                    break;
                }
                let raw = u64::from_be_bytes(ext);
                usize::try_from(raw)
                    .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frame too large"))?
            }
            len => len as usize,
        };

        if payload_len > MAX_FRAME_BYTES {
            let _ = write_unmasked_frame(stream, 0x8, &[]);
            break;
        }

        let mask = if masked {
            let mut m = [0u8; 4];
            if !read_exact_or_shutdown(stream, &mut m, shutdown)? {
                break;
            }
            Some(m)
        } else {
            return write_unmasked_frame(stream, 0x8, &[]);
        };

        let mut payload = vec![0u8; payload_len];
        if !read_exact_or_shutdown(stream, &mut payload, shutdown)? {
            break;
        }
        if let Some(m) = mask {
            for (idx, b) in payload.iter_mut().enumerate() {
                *b ^= m[idx % 4];
            }
        }

        match opcode {
            0x0 => {
                let Some(ref mut acc) = fragmented_text else {
                    let _ = write_unmasked_frame(stream, 0x8, &[]);
                    break;
                };
                if acc.len().saturating_add(payload.len()) > MAX_FRAME_BYTES {
                    let _ = write_unmasked_frame(stream, 0x8, &[]);
                    break;
                }
                acc.extend_from_slice(&payload);
                if fin {
                    let full = fragmented_text.take().unwrap_or_default();
                    handle_text_message(stream, &full, on_message)?;
                }
            }
            0x1 => {
                if fragmented_text.is_some() {
                    let _ = write_unmasked_frame(stream, 0x8, &[]);
                    break;
                }
                if fin {
                    handle_text_message(stream, &payload, on_message)?;
                } else {
                    fragmented_text = Some(payload);
                }
            }
            0x8 => {
                let _ = write_unmasked_frame(stream, 0x8, &[]);
                break;
            }
            0x9 => {
                write_unmasked_frame(stream, 0xA, &payload)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn write_unmasked_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut header = Vec::with_capacity(10);
    header.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    if len < 126 {
        header.push(len as u8);
    } else if len <= u16::MAX as usize {
        header.push(126);
        header.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        header.push(127);
        header.extend_from_slice(&(len as u64).to_be_bytes());
    }
    stream.write_all(&header)?;
    if !payload.is_empty() {
        stream.write_all(payload)?;
    }
    stream.flush()
}

fn compute_ws_accept(client_key: &str) -> String {
    let mut input = Vec::with_capacity(client_key.len() + WS_GUID.len());
    input.extend_from_slice(client_key.as_bytes());
    input.extend_from_slice(WS_GUID.as_bytes());
    base64_encode(&sha1_digest(&input))
}

fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0x00);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connect_and_upgrade(addr: SocketAddr) -> TcpStream {
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let req = "GET /ws HTTP/1.1\r\n\
                   Host: 127.0.0.1\r\n\
                   Upgrade: websocket\r\n\
                   Connection: Upgrade\r\n\
                   Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                   Sec-WebSocket-Version: 13\r\n\
                   \r\n";
        stream.write_all(req.as_bytes()).unwrap();
        let mut buf = Vec::new();
        let mut b = [0u8; 1];
        while !buf.ends_with(b"\r\n\r\n") {
            let n = stream.read(&mut b).unwrap();
            assert!(n > 0);
            buf.push(b[0]);
        }
        assert!(String::from_utf8(buf)
            .unwrap()
            .starts_with("HTTP/1.1 101 Switching Protocols"));
        stream
    }

    fn encode_masked(fin: bool, opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
        let first = if fin { 0x80 | opcode } else { opcode };
        let mut out = vec![first, 0x80 | (payload.len() as u8)];
        out.extend_from_slice(&mask);
        for (i, b) in payload.iter().enumerate() {
            out.push(b ^ mask[i % 4]);
        }
        out
    }

    #[test]
    fn fragmented_text_frame_is_reassembled_and_echoed() {
        let server = WsServer::bind("127.0.0.1:0").unwrap();
        let mut stream = connect_and_upgrade(server.local_addr().unwrap());

        stream
            .write_all(&encode_masked(false, 0x1, b"hello ", [1, 2, 3, 4]))
            .unwrap();
        stream
            .write_all(&encode_masked(true, 0x0, b"world", [5, 6, 7, 8]))
            .unwrap();
        stream.flush().unwrap();

        let mut hdr = [0u8; 2];
        stream.read_exact(&mut hdr).unwrap();
        assert_eq!(hdr[0], 0x81);
        assert_eq!(hdr[1] & 0x80, 0);
        let len = (hdr[1] & 0x7f) as usize;
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).unwrap();
        assert_eq!(&body, b"hello world");

        server.shutdown();
    }

    #[test]
    fn unexpected_continuation_frame_closes_connection() {
        let server = WsServer::bind("127.0.0.1:0").unwrap();
        let mut stream = connect_and_upgrade(server.local_addr().unwrap());

        stream
            .write_all(&encode_masked(true, 0x0, b"orphan", [9, 8, 7, 6]))
            .unwrap();
        stream.flush().unwrap();

        let mut hdr = [0u8; 2];
        stream.read_exact(&mut hdr).unwrap();
        assert_eq!(hdr, [0x88, 0x00]);

        server.shutdown();
    }
}

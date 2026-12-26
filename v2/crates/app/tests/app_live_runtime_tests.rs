//! Offline integration tests for `app::LiveRuntime` (Slice L4).

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app::{AppError, LiveRuntime};
use hal_drm_egl::LinuxFbScanout;

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let pid = std::process::id();
        let seq = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("zephyr-{prefix}-{pid}-{nanos}-{seq}"));
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn create_temp_fb(root: &Path) -> (PathBuf, LinuxFbScanout) {
    let fb_path = root.join("fb0");
    let sysfs_dir = root.join("sysfs-fb0");
    fs::create_dir_all(&sysfs_dir).expect("create temp sysfs dir");
    fs::write(&fb_path, []).expect("create temp fb file");
    fs::write(sysfs_dir.join("virtual_size"), "64,36\n").expect("write virtual_size");
    fs::write(sysfs_dir.join("bits_per_pixel"), "16\n").expect("write bits_per_pixel");
    let scanout = LinuxFbScanout::new(&fb_path, &sysfs_dir).expect("construct LinuxFbScanout");
    (fb_path, scanout)
}

fn http_get(addr: SocketAddr, path: &str) -> (String, String, String) {
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).expect("connect http");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("set read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .expect("set write timeout");

    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).expect("write http request");
    stream.flush().expect("flush http request");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read http response");
    let text = String::from_utf8(raw).expect("utf-8 http response");
    let (headers, body) = text
        .split_once("\r\n\r\n")
        .expect("http header/body separator");
    let status = headers.lines().next().unwrap_or_default().to_owned();
    (status, headers.to_owned(), body.to_owned())
}

fn ws_connect(addr: SocketAddr) -> TcpStream {
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).expect("connect ws");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("set ws read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .expect("set ws write timeout");

    let req = "GET /ws HTTP/1.1\r\n\
               Host: 127.0.0.1\r\n\
               Upgrade: websocket\r\n\
               Connection: Upgrade\r\n\
               Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
               Sec-WebSocket-Version: 13\r\n\
               \r\n";
    stream.write_all(req.as_bytes()).expect("write ws upgrade");
    stream.flush().expect("flush ws upgrade");

    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        let n = stream.read(&mut byte).expect("read ws upgrade response");
        assert!(n > 0, "unexpected EOF during ws upgrade");
        buf.push(byte[0]);
    }
    let response = String::from_utf8(buf).expect("utf-8 ws upgrade response");
    assert!(
        response.starts_with("HTTP/1.1 101 Switching Protocols"),
        "expected 101 Switching Protocols, got: {response}"
    );
    stream
}

fn ws_send_masked_text(stream: &mut TcpStream, payload: &str, mask: [u8; 4]) {
    let bytes = payload.as_bytes();
    assert!(bytes.len() < 126, "test payload must fit in 7-bit length");
    let mut frame = Vec::with_capacity(6 + bytes.len());
    frame.push(0x81);
    frame.push(0x80 | (bytes.len() as u8));
    frame.extend_from_slice(&mask);
    for (i, b) in bytes.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    stream.write_all(&frame).expect("write masked ws frame");
    stream.flush().expect("flush masked ws frame");
}

fn ws_read_text(stream: &mut TcpStream) -> String {
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).expect("read ws frame header");
    assert_eq!(hdr[0], 0x81, "expected final text frame (0x81)");
    assert_eq!(hdr[1] & 0x80, 0, "server frame must not be masked");

    let len = match hdr[1] & 0x7f {
        126 => {
            let mut ext = [0u8; 2];
            stream.read_exact(&mut ext).expect("read 16-bit ws length");
            u16::from_be_bytes(ext) as usize
        }
        n => n as usize,
    };

    let mut body = vec![0u8; len];
    stream.read_exact(&mut body).expect("read ws frame payload");
    String::from_utf8(body).expect("utf-8 ws text payload")
}

#[test]
fn start_renders_initial_home_frame_to_temp_framebuffer() {
    let tmp = TempDirGuard::new("l4-init-fb");
    let data_dir = tmp.path().join("data");
    let (fb_path, fb) = create_temp_fb(tmp.path());

    let runtime: LiveRuntime =
        LiveRuntime::start("127.0.0.1:0", &data_dir, Some(fb)).expect("start LiveRuntime");

    assert!(
        runtime.presented_frames() >= 1,
        "expected initial Home render to increment presented_frames, got {}",
        runtime.presented_frames()
    );

    let bytes = fs::read(&fb_path).expect("read temp framebuffer bytes");
    assert_eq!(
        bytes.len(),
        64 * 36 * 2,
        "expected 64x36 RGB565 frame size"
    );
    assert!(
        bytes.iter().any(|&b| b != 0),
        "expected initial Home framebuffer to contain non-zero pixel bytes"
    );

    runtime.shutdown();
}

#[test]
fn get_root_and_index_serve_phone_remote_html() {
    let tmp = TempDirGuard::new("l4-remote-html");
    let data_dir = tmp.path().join("data");
    let (_, fb) = create_temp_fb(tmp.path());

    let runtime =
        LiveRuntime::start("127.0.0.1:0", &data_dir, Some(fb)).expect("start LiveRuntime");
    let addr = runtime.local_addr().expect("runtime local_addr");

    for path in ["/", "/index.html"] {
        let (status, headers, body) = http_get(addr, path);
        assert!(
            status.starts_with("HTTP/1.1 200 OK"),
            "{path}: expected 200 OK, got {status}"
        );
        assert!(
            headers.to_ascii_lowercase().contains("text/html"),
            "{path}: expected text/html content type, got headers:\n{headers}"
        );
        assert!(
            body.contains("WebSocket"),
            "{path}: HTML should reference WebSocket"
        );
        assert!(body.contains("Back"), "{path}: HTML should contain Back control");
        assert!(body.contains("Home"), "{path}: HTML should contain Home control");
        assert!(body.contains("Down"), "{path}: HTML should contain Down control");
        let lower = body.to_ascii_lowercase();
        assert!(
            lower.contains("vol") && lower.contains("mute"),
            "{path}: HTML should contain volume and mute controls"
        );
    }

    runtime.shutdown();
}

#[test]
fn get_health_returns_ok_json() {
    let tmp = TempDirGuard::new("l4-health");
    let data_dir = tmp.path().join("data");

    let runtime = LiveRuntime::start("127.0.0.1:0", &data_dir, None).expect("start LiveRuntime");
    let addr = runtime.local_addr().expect("runtime local_addr");

    let (status, headers, body) = http_get(addr, "/health");
    assert!(
        status.starts_with("HTTP/1.1 200 OK"),
        "expected 200 OK, got {status}"
    );
    assert!(
        headers.to_ascii_lowercase().contains("application/json"),
        "expected application/json header, got:\n{headers}"
    );
    let trimmed = body.trim();
    assert!(
        trimmed.starts_with('{') && trimmed.ends_with('}'),
        "expected JSON object body, got: {trimmed}"
    );
    assert!(
        trimmed.contains("\"ok\":true"),
        "expected ok:true in health JSON, got: {trimmed}"
    );

    runtime.shutdown();
}

#[test]
fn ws_key_commands_return_json_state_and_increment_presented_frames() {
    let tmp = TempDirGuard::new("l4-ws-keys");
    let data_dir = tmp.path().join("data");
    let (_, fb) = create_temp_fb(tmp.path());

    let runtime =
        LiveRuntime::start("127.0.0.1:0", &data_dir, Some(fb)).expect("start LiveRuntime");
    let addr = runtime.local_addr().expect("runtime local_addr");
    let mut ws = ws_connect(addr);

    let mut prev_frames = runtime.presented_frames();
    assert!(prev_frames >= 1, "expected initial frame before ws keys");

    let cases = [
        (r#"{"key":"Down"}"#, [0x11, 0x22, 0x33, 0x44]),
        (r#"{"key":"Back"}"#, [0x55, 0x66, 0x77, 0x88]),
        (r#"{"key":"Home"}"#, [0x99, 0xaa, 0xbb, 0xcc]),
    ];

    for (cmd, mask) in cases {
        ws_send_masked_text(&mut ws, cmd, mask);
        let reply = ws_read_text(&mut ws);
        let trimmed = reply.trim();
        assert!(
            trimmed.starts_with('{') && trimmed.ends_with('}'),
            "expected JSON state event for {cmd}, got: {trimmed}"
        );

        let now_frames = runtime.presented_frames();
        assert!(
            now_frames > prev_frames,
            "expected presented_frames to increment after {cmd}: before={prev_frames}, after={now_frames}"
        );
        prev_frames = now_frames;
    }

    drop(ws);
    runtime.shutdown();
}

#[test]
fn shutdown_stops_live_runtime_listener_cleanly() {
    let tmp = TempDirGuard::new("l4-shutdown");
    let data_dir = tmp.path().join("data");

    let runtime: LiveRuntime =
        LiveRuntime::start("127.0.0.1:0", &data_dir, None).expect("start LiveRuntime");
    let addr = runtime.local_addr().expect("runtime local_addr");

    let (status, _, _) = http_get(addr, "/health");
    assert!(status.starts_with("HTTP/1.1 200 OK"));

    runtime.shutdown();

    let after = TcpStream::connect_timeout(&addr, Duration::from_millis(300));
    assert!(
        after.is_err(),
        "expected listener on {addr} to be closed after shutdown"
    );
}

#[test]
fn start_returns_app_error_on_invalid_bind_addr() {
    let tmp = TempDirGuard::new("l4-invalid-bind");
    let data_dir = tmp.path().join("data");

    let err = LiveRuntime::start("not-a-valid-addr:99999", &data_dir, None)
        .err()
        .expect("invalid bind_addr should return AppError");
    assert!(matches!(err, AppError::Backend { .. }));
}

#![cfg(target_os = "linux")]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use player_mpv::{LinuxMpvDriver, MpvDriver, MpvError};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(0);

struct TempSocketDir {
    path: PathBuf,
}

impl TempSocketDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("mpv-{tag}-{}-{id}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).expect("create temp socket dir");
        Self { path }
    }

    fn socket_path(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempSocketDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn bind_mock_listener(socket_path: &Path) -> UnixListener {
    UnixListener::bind(socket_path).expect("bind mock unix socket")
}

#[test]
fn connect_ipc_returns_error_when_socket_missing() {
    let dir = TempSocketDir::new("miss");
    let missing = dir.socket_path("missing.sock");

    let err = LinuxMpvDriver::connect_ipc(&missing).expect_err("missing socket must fail");
    assert!(
        matches!(err, MpvError::Driver(_)),
        "expected MpvError::Driver for missing socket, got: {err:?}"
    );
}

#[test]
fn sends_loadfile_pause_volume_and_stop_json_ipc_commands() {
    let dir = TempSocketDir::new("cmds");
    let sock_path = dir.socket_path("mpv.sock");
    let listener = bind_mock_listener(&sock_path);

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept client");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("set read timeout");
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut received = Vec::new();

        for _ in 0..4 {
            let mut line = String::new();
            let n = reader.read_line(&mut line).expect("read ipc command line");
            assert!(n > 0, "expected JSON IPC command line from driver");
            received.push(line.trim().to_string());
            stream
                .write_all(b"{\"error\":\"success\"}\n")
                .expect("write ipc success reply");
            stream.flush().expect("flush reply");
        }

        received
    });

    let mut driver = LinuxMpvDriver::connect_ipc(&sock_path).expect("connect to mock mpv socket");
    driver
        .load_file("https://example.com/stream.mp4")
        .expect("loadfile succeeds");
    driver.set_paused(true).expect("set_paused succeeds");
    driver.set_volume(42).expect("set_volume succeeds");
    driver.stop().expect("stop succeeds");

    let commands = server.join().expect("mock server thread panicked");
    assert_eq!(commands.len(), 4, "expected 4 IPC commands, got: {commands:?}");

    assert!(
        commands[0].contains("\"command\"")
            && commands[0].contains("\"loadfile\"")
            && commands[0].contains("https://example.com/stream.mp4"),
        "unexpected loadfile payload: {}",
        commands[0]
    );
    assert!(
        commands[1].contains("\"command\"")
            && commands[1].contains("\"set_property\"")
            && commands[1].contains("\"pause\"")
            && commands[1].contains("true"),
        "unexpected pause payload: {}",
        commands[1]
    );
    assert!(
        commands[2].contains("\"command\"")
            && commands[2].contains("\"set_property\"")
            && commands[2].contains("\"volume\"")
            && commands[2].contains("42"),
        "unexpected volume payload: {}",
        commands[2]
    );
    assert!(
        commands[3].contains("\"command\"") && commands[3].contains("\"stop\""),
        "unexpected stop payload: {}",
        commands[3]
    );
}

#[test]
fn surfaces_mpv_json_error_reply_as_driver_error() {
    let dir = TempSocketDir::new("err");
    let sock_path = dir.socket_path("mpv.sock");
    let listener = bind_mock_listener(&sock_path);

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept client");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("set read timeout");
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read ipc command");
        assert!(n > 0, "expected command before error reply");
        stream
            .write_all(b"{\"error\":\"property not found\"}\n")
            .expect("write error reply");
        stream.flush().expect("flush error reply");
    });

    let mut driver = LinuxMpvDriver::connect_ipc(&sock_path).expect("connect to mock mpv socket");
    let err = driver
        .set_paused(true)
        .expect_err("mpv error reply must return Err");

    server.join().expect("mock server thread panicked");
    match err {
        MpvError::Driver(msg) => assert!(
            msg.contains("property not found"),
            "expected error message to contain mpv reason, got: {msg}"
        ),
        other => panic!("expected MpvError::Driver, got: {other:?}"),
    }
}

#[test]
fn disconnected_ipc_socket_returns_error_without_panicking() {
    let dir = TempSocketDir::new("disc");
    let sock_path = dir.socket_path("mpv.sock");
    let listener = bind_mock_listener(&sock_path);

    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept client");
        drop(stream);
    });

    let mut driver = LinuxMpvDriver::connect_ipc(&sock_path).expect("connect to mock mpv socket");
    server.join().expect("mock server thread panicked");

    let err = driver
        .load_file("https://example.com/video.mp4")
        .expect_err("closed socket must return an error");
    assert!(
        matches!(err, MpvError::Driver(_)),
        "expected MpvError::Driver for disconnected socket, got: {err:?}"
    );
}

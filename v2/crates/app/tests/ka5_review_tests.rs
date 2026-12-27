//! Regression tests for KA-5 auto-review findings on `app`.
//!
//! Covers:
//! - `SimApp` keeps `router_rx` live, records OS commands via `SimOsCommandPort`,
//!   resolves known catalog items via `SimStreamResolver`, and drains/applies
//!   router commands via `drain_effect_commands()`.
//! - `load_ui_remote_pwa_html()` resolves the canonical `ui-remote-pwa` asset
//!   independent of CWD and returns `Err` when `ZEPHYR_REMOTE_PWA_DIR` points
//!   to a missing directory (no hand-written HTML fallback).

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::Duration;

use app::{build_sim_app, load_ui_remote_pwa_html, AppError, LiveRuntime, RecordedOsCommand};
use contracts::common::PlaybackGen;
use contracts::kernel::{ClientCommand, CoreEvent, PlaybackPhase};
use kernel::KernelIngressPort;
use kernel_playback::PlaybackEffect;
use kernel_ports::MediaEvent;

static ENV_CWD_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn sim_app_records_play_os_command_and_drains_router_commands() {
    let mut app = build_sim_app();
    let sub = app.kernel().subscribe();

    // Seed playback state for gen 1 so StreamReady transitions cleanly.
    app.kernel_mut()
        .submit_command(ClientCommand::Play {
            media_id: "mock-live-1".to_owned(),
            gen: PlaybackGen(1),
        })
        .expect("Play command should enqueue");
    app.kernel_mut()
        .drain_all()
        .expect("draining Play command should succeed");

    // 1. Known catalog item resolves and records an OS play command.
    app.effects_mut().execute(PlaybackEffect::ResolveAndPlay {
        media_id: "mock-live-1".to_owned(),
        gen: PlaybackGen(1),
    });
    app.effects_mut().join_all();

    let recorded = app.recorded_os_commands();
    assert!(
        recorded.iter().any(|cmd| matches!(
            cmd,
            RecordedOsCommand::Play(spec) if spec.gen == 1 && spec.url.contains("mock-live-1")
        )),
        "expected SimOsCommandPort to record Play for mock-live-1, got: {recorded:?}"
    );

    // 2. MediaEvent::Started flows through router_rx -> drain_effect_commands() -> KernelRouter.
    app.effects().pump_media_event(MediaEvent::Started { gen: 1 });
    let drained_started = app.drain_effect_commands();
    assert_eq!(drained_started, 1, "expected StreamReady command to be drained");

    let mut saw_playing = false;
    while let Some(ev) = sub.try_recv() {
        if let CoreEvent::PlaybackState { snapshot, .. } = ev {
            if snapshot.gen == PlaybackGen(1) && snapshot.phase == PlaybackPhase::Playing {
                saw_playing = true;
            }
        }
    }
    assert!(saw_playing, "expected Playing PlaybackState event after draining StreamReady");

    // 3. Unknown media ID emits StreamFailed on router_rx and is drained/applied.
    app.effects_mut().execute(PlaybackEffect::ResolveAndPlay {
        media_id: "does-not-exist".to_owned(),
        gen: PlaybackGen(2),
    });
    app.effects_mut().join_all();
    let drained_failed = app.drain_effect_commands();
    assert_eq!(
        drained_failed, 1,
        "expected StreamFailed command for unknown media ID to be drained"
    );
}

#[test]
fn load_ui_remote_pwa_html_errors_when_override_dir_is_missing_from_temp_cwd() {
    let _guard = ENV_CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let orig_cwd = std::env::current_dir().expect("read current_dir");
    let orig_env = std::env::var_os("ZEPHYR_REMOTE_PWA_DIR");

    let tmp_cwd = std::env::temp_dir().join(format!("zephyr_ka5_cwd_{}", std::process::id()));
    let missing_dir = std::env::temp_dir().join(format!(
        "zephyr_ka5_missing_pwa_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp_cwd);
    let _ = fs::remove_dir_all(&missing_dir);
    fs::create_dir_all(&tmp_cwd).expect("create temp cwd");

    std::env::set_current_dir(&tmp_cwd).expect("chdir to temp cwd");
    std::env::set_var("ZEPHYR_REMOTE_PWA_DIR", &missing_dir);
    let missing_result = load_ui_remote_pwa_html();

    std::env::remove_var("ZEPHYR_REMOTE_PWA_DIR");
    let default_from_temp_cwd = load_ui_remote_pwa_html();

    // Restore original process state before asserting.
    std::env::set_current_dir(&orig_cwd).expect("restore current_dir");
    match orig_env {
        Some(val) => std::env::set_var("ZEPHYR_REMOTE_PWA_DIR", val),
        None => std::env::remove_var("ZEPHYR_REMOTE_PWA_DIR"),
    }
    let _ = fs::remove_dir_all(&tmp_cwd);

    match missing_result {
        Err(AppError::Backend { target, reason }) => {
            assert_eq!(target, "live");
            assert!(
                reason.contains("ZEPHYR_REMOTE_PWA_DIR"),
                "error reason should mention ZEPHYR_REMOTE_PWA_DIR, got: {reason}"
            );
        }
        other => panic!(
            "expected Err(AppError::Backend) for missing ZEPHYR_REMOTE_PWA_DIR, got: {other:?}"
        ),
    }

    let html = default_from_temp_cwd
        .expect("canonical ui-remote-pwa index.html should resolve independent of CWD");
    assert_eq!(
        html,
        include_str!("../../../ui/packages/ui-remote-pwa/index.html"),
        "default load_ui_remote_pwa_html() must return embedded canonical ui-remote-pwa/index.html"
    );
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
            stream.read_exact(&mut ext).expect("read 16-bit ws len");
            u16::from_be_bytes(ext) as usize
        }
        n => n as usize,
    };
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).expect("read ws payload");
    String::from_utf8(payload).expect("utf-8 ws payload")
}

#[test]
fn ws_accepts_canonical_v1_hardware_key_envelope_from_ui_remote_pwa() {
    let data_dir = std::env::temp_dir().join(format!("zephyr_ka5_ws_v1_{}", std::process::id()));
    let _ = fs::remove_dir_all(&data_dir);

    let runtime =
        LiveRuntime::start("127.0.0.1:0", &data_dir, None).expect("start LiveRuntime");
    let addr = runtime.local_addr().expect("runtime local_addr");
    let mut ws = ws_connect(addr);

    let cases = [
        (
            r#"{"protocol":{"version":1},"payload":{"HardwareKey":"Select"}}"#,
            [0x11, 0x22, 0x33, 0x44],
            r#""screen":"catalog""#,
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"HardwareKey":"VolumeUp"}}"#,
            [0x22, 0x33, 0x44, 0x55],
            r#""volume":70"#,
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"HardwareKey":"VolumeDown"}}"#,
            [0x33, 0x44, 0x55, 0x66],
            r#""volume":65"#,
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"HardwareKey":"PlayPause"}}"#,
            [0x44, 0x55, 0x66, 0x77],
            r#""playback":"playing""#,
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"HardwareKey":"PlayPause"}}"#,
            [0x55, 0x66, 0x77, 0x88],
            r#""playback":"paused""#,
        ),
    ];

    for (cmd, mask, expected_fragment) in cases {
        ws_send_masked_text(&mut ws, cmd, mask);
        let reply = ws_read_text(&mut ws);
        assert!(
            reply.contains(r#""type":"state""#),
            "expected state reply for {cmd}, got: {reply}"
        );
        assert!(
            reply.contains(expected_fragment),
            "expected {expected_fragment} for {cmd}, got: {reply}"
        );
    }

    // Wrong protocol version must be rejected with a WebSocket Close frame (0x88).
    ws_send_masked_text(
        &mut ws,
        r#"{"protocol":{"version":2},"payload":{"HardwareKey":"Select"}}"#,
        [0x66, 0x77, 0x88, 0x99],
    );
    let mut close_hdr = [0u8; 2];
    ws.read_exact(&mut close_hdr)
        .expect("read close frame header for unsupported protocol version");
    assert_eq!(
        close_hdr[0], 0x88,
        "expected Close frame (0x88) for unsupported protocol version, got: 0x{:02x}",
        close_hdr[0]
    );

    drop(ws);
    runtime.shutdown();
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn ws_handles_audio_control_set_volume_and_all_pwa_commands() {
    let data_dir =
        std::env::temp_dir().join(format!("zephyr_ka5_ws_volume_{}", std::process::id()));
    let _ = fs::remove_dir_all(&data_dir);

    let runtime =
        LiveRuntime::start("127.0.0.1:0", &data_dir, None).expect("start LiveRuntime");
    let addr = runtime.local_addr().expect("runtime local_addr");
    let mut ws = ws_connect(addr);

    let volume_cases = [
        (
            r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":42}}}}"#,
            [0x12, 0x23, 0x34, 0x45],
            r#""volume":42"#,
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":150}}}}"#,
            [0x23, 0x34, 0x45, 0x56],
            r#""volume":100"#,
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":-5}}}}"#,
            [0x34, 0x45, 0x56, 0x67],
            r#""volume":0"#,
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":80}}}}"#,
            [0x45, 0x56, 0x67, 0x78],
            r#""volume":80"#,
        ),
    ];

    for (cmd, mask, expected_volume) in volume_cases {
        ws_send_masked_text(&mut ws, cmd, mask);
        let reply = ws_read_text(&mut ws);
        assert!(
            reply.contains(r#""type":"state""#),
            "expected state reply for {cmd}, got: {reply}"
        );
        assert!(
            reply.contains(expected_volume),
            "expected {expected_volume} for {cmd}, got: {reply}"
        );
    }

    // Verify every HardwareKey emitted by v2/ui/packages/ui-remote-pwa/index.html succeeds.
    for (idx, key) in [
        "PlayPause",
        "Up",
        "Left",
        "Select",
        "Right",
        "Down",
        "Back",
        "Home",
        "VolumeDown",
        "VolumeUp",
        "Mute",
    ]
    .iter()
    .enumerate()
    {
        let cmd = format!(r#"{{"protocol":{{"version":1}},"payload":{{"HardwareKey":"{key}"}}}}"#);
        let m = (idx as u8).wrapping_add(1);
        ws_send_masked_text(&mut ws, &cmd, [m, m ^ 0x55, m ^ 0xaa, m.wrapping_mul(3)]);
        let reply = ws_read_text(&mut ws);
        assert!(
            reply.contains(r#""type":"state""#),
            "expected state reply for HardwareKey {key}, got: {reply}"
        );
    }

    drop(ws);
    runtime.shutdown();
    let _ = fs::remove_dir_all(&data_dir);
}

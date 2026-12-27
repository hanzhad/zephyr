//! Regression tests verifying LiveRuntime WS command handling stays aligned
//! with canonical `kernel_transport_ws::decode_command_frame`.

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use app::LiveRuntime;
use contracts::common::KeyCode;
use contracts::kernel::{AudioControlCmd, ClientCommand};
use kernel_transport_ws::decode_command_frame;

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
               Sec-WebSocket-Version: 13\r\n\r\n";
    stream.write_all(req.as_bytes()).expect("send ws upgrade");

    let mut response = [0u8; 512];
    let n = stream.read(&mut response).expect("read ws upgrade response");
    let head = String::from_utf8_lossy(&response[..n]);
    assert!(
        head.starts_with("HTTP/1.1 101"),
        "expected 101 Switching Protocols, got: {head}"
    );
    stream
}

fn ws_send_masked_text(stream: &mut TcpStream, text: &str, mask: [u8; 4]) {
    let payload = text.as_bytes();
    assert!(payload.len() < 126, "test helper expects short frames");
    let mut frame = Vec::with_capacity(6 + payload.len());
    frame.push(0x81);
    frame.push(0x80 | (payload.len() as u8));
    frame.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    stream.write_all(&frame).expect("write masked ws frame");
}

fn ws_read_text(stream: &mut TcpStream) -> String {
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).expect("read ws frame header");
    assert_eq!(hdr[0] & 0x0f, 0x1, "expected text frame opcode");
    assert_eq!(hdr[1] & 0x80, 0, "server frames must be unmasked");
    let len = match hdr[1] & 0x7f {
        126 => {
            let mut ext = [0u8; 2];
            stream.read_exact(&mut ext).expect("read 16-bit len");
            u16::from_be_bytes(ext) as usize
        }
        127 => {
            let mut ext = [0u8; 8];
            stream.read_exact(&mut ext).expect("read 64-bit len");
            u64::from_be_bytes(ext) as usize
        }
        n => n as usize,
    };
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).expect("read ws payload");
    String::from_utf8(payload).expect("utf-8 ws payload")
}

#[test]
fn live_runtime_matches_canonical_decode_command_frame() {
    let data_dir =
        std::env::temp_dir().join(format!("zephyr_ka5a_review_{}", std::process::id()));
    let _ = fs::remove_dir_all(&data_dir);

    let runtime =
        LiveRuntime::start("127.0.0.1:0", &data_dir, None).expect("start LiveRuntime");
    let addr = runtime.local_addr().expect("runtime local_addr");
    let mut ws = ws_connect(addr);

    let cases = [
        (
            r#"{"protocol":{"version":1},"payload":{"HardwareKey":"Select"}}"#,
            [0x11, 0x22, 0x33, 0x44],
            true,
            Some(ClientCommand::HardwareKey(KeyCode::Select)),
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"HardwareKey":"VolumeUp"}}"#,
            [0x22, 0x33, 0x44, 0x55],
            true,
            Some(ClientCommand::HardwareKey(KeyCode::VolumeUp)),
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":42}}}}"#,
            [0x33, 0x44, 0x55, 0x66],
            true,
            Some(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
                level_pct: 42,
            })),
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":150}}}}"#,
            [0x44, 0x55, 0x66, 0x77],
            false,
            // Note: canonical ClientCommand uses plain `u8`, so decode_command_frame
            // accepts 150; LiveRuntime additionally enforces `level_pct <= 100`.
            Some(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
                level_pct: 150,
            })),
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":-5}}}}"#,
            [0x55, 0x66, 0x77, 0x88],
            false,
            None,
        ),
        (
            r#"{"protocol":{"version":1},"payload":{"AudioControl":{"SetVolume":{"level_pct":42.6}}}}"#,
            [0x66, 0x77, 0x88, 0x99],
            false,
            None,
        ),
    ];

    for (raw, mask, live_should_accept, expected_decoded) in cases {
        let decoded = decode_command_frame(raw);
        match expected_decoded {
            Some(expected_cmd) => {
                assert_eq!(
                    decoded.expect("decode_command_frame should succeed"),
                    expected_cmd,
                    "unexpected decoded command for {raw}"
                );
            }
            None => {
                assert!(
                    decoded.is_err(),
                    "decode_command_frame should reject {raw}, got: {decoded:?}"
                );
            }
        }

        ws_send_masked_text(&mut ws, raw, mask);
        let reply = ws_read_text(&mut ws);
        if live_should_accept {
            assert!(
                reply.contains(r#""type":"state""#),
                "expected state reply for {raw}, got: {reply}"
            );
        } else {
            assert!(
                reply.contains(r#""type":"error""#),
                "expected error reply for {raw}, got: {reply}"
            );
        }
    }

    drop(ws);
    runtime.shutdown();
    let _ = fs::remove_dir_all(&data_dir);
}

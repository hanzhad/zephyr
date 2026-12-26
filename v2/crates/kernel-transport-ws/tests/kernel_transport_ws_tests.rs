//! Offline acceptance tests for `kernel-transport-ws` JSON framing,
//! `KernelProtocol v1` version checks, and payload size guards.
//!
//! Expected public API surface in `kernel_transport_ws`:
//! - `pub const MAX_FRAME_BYTES: usize;`
//! - `pub enum FrameError { MalformedJson, PayloadTooLarge { actual: usize, max: usize }, VersionMismatch { expected: u32, actual: u32 } }`
//! - `pub struct FrameEnvelope<T> { pub protocol: KernelProtocol, pub payload: T }`
//! - `pub fn validate_frame_size(raw: &str, max_bytes: usize) -> Result<(), FrameError>`
//! - `pub fn encode_command_frame(cmd: &ClientCommand) -> Result<String, FrameError>`
//! - `pub fn decode_command_frame(raw: &str) -> Result<ClientCommand, FrameError>`
//! - `pub fn encode_event_frame(event: &CoreEvent) -> Result<String, FrameError>`
//! - `pub fn decode_event_frame(raw: &str) -> Result<CoreEvent, FrameError>`

use contracts::common::{DeviceId, KeyCode, PlaybackGen};
use contracts::kernel::{
    AudioControlCmd, AudioSnapshot, ClientCommand, CoreEvent, KernelProtocol, PlaybackPhase,
    PlaybackSnapshot, ToastKind, KERNEL_PROTOCOL_VERSION,
};
use contracts::os::{AudioOutputKind, AudioRoute};
use kernel_transport_ws::{
    decode_command_frame, decode_event_frame, encode_command_frame, encode_event_frame,
    validate_frame_size, FrameEnvelope, FrameError, MAX_FRAME_BYTES,
};

fn sample_audio_route() -> AudioRoute {
    AudioRoute {
        kind: AudioOutputKind::Hdmi,
        device_id: DeviceId("alsa:hdmi:0".to_string()),
        label: "HDMI TV".to_string(),
    }
}

#[test]
fn command_frame_roundtrip_all_variants() {
    let commands = vec![
        ClientCommand::Play {
            media_id: "yt:dQw4w9WgXcQ".to_string(),
            gen: PlaybackGen(7),
        },
        ClientCommand::Stop {
            expected_gen: PlaybackGen(7),
        },
        ClientCommand::Pause {
            expected_gen: PlaybackGen(8),
        },
        ClientCommand::Resume {
            expected_gen: PlaybackGen(8),
        },
        ClientCommand::Seek {
            expected_gen: PlaybackGen(9),
            position_sec: 120,
        },
        ClientCommand::AudioControl(AudioControlCmd::SetVolume { level_pct: 65 }),
        ClientCommand::AudioControl(AudioControlCmd::SetMute { muted: true }),
        ClientCommand::AudioControl(AudioControlCmd::SelectDevice {
            device_id: DeviceId("bt:aa:bb:cc".to_string()),
        }),
        ClientCommand::Resync { since_rev: 42 },
        ClientCommand::HardwareKey(KeyCode::PlayPause),
    ];

    for cmd in commands {
        let encoded = encode_command_frame(&cmd).expect("command encode should succeed");
        let envelope: FrameEnvelope<ClientCommand> =
            serde_json::from_str(&encoded).expect("encoded frame must be valid JSON envelope");
        assert_eq!(envelope.protocol, KernelProtocol::v1());
        assert_eq!(envelope.protocol.version, KERNEL_PROTOCOL_VERSION);

        let decoded = decode_command_frame(&encoded).expect("command decode should succeed");
        assert_eq!(decoded, cmd);
    }
}

#[test]
fn event_frame_roundtrip_all_variants() {
    let events = vec![
        CoreEvent::Toast {
            kind: ToastKind::AudioFallback,
            message: "Switched to HDMI audio".to_string(),
        },
        CoreEvent::PlaybackState {
            state_rev: 11,
            snapshot: PlaybackSnapshot {
                phase: PlaybackPhase::Playing,
                gen: PlaybackGen(3),
                media_id: Some("sweettv:ch-1".to_string()),
                position_sec: 45,
            },
        },
        CoreEvent::AudioState {
            state_rev: 12,
            snapshot: AudioSnapshot {
                volume_pct: 80,
                muted: false,
                active_route: sample_audio_route(),
                is_fallback: true,
            },
        },
        CoreEvent::HardwareKey(KeyCode::Home),
    ];

    for event in events {
        let encoded = encode_event_frame(&event).expect("event encode should succeed");
        let envelope: FrameEnvelope<CoreEvent> =
            serde_json::from_str(&encoded).expect("encoded event must be valid JSON envelope");
        assert_eq!(envelope.protocol, KernelProtocol::v1());
        assert_eq!(envelope.protocol.version, KERNEL_PROTOCOL_VERSION);

        let decoded = decode_event_frame(&encoded).expect("event decode should succeed");
        assert_eq!(decoded, event);
    }
}

#[test]
fn malformed_json_command_is_rejected() {
    let invalid_frames = [
        "",
        "   ",
        "{not valid json",
        "{}",
        r#"{"protocol":{"version":1}}"#,
        r#"{"payload":{"Resync":{"since_rev":1}}}"#,
        r#"{"protocol":{"version":1},"payload":{"UnknownVariant":{}}}"#,
    ];

    for raw in invalid_frames {
        let err = decode_command_frame(raw).expect_err("malformed command frame must fail");
        assert_eq!(err, FrameError::MalformedJson, "input was: {raw:?}");
    }
}

#[test]
fn malformed_json_event_is_rejected() {
    let invalid_frames = [
        "",
        "[1, 2, 3]",
        r#"{"protocol":{"version":1},"payload":{"Bogus":true}}"#,
        r#"{"protocol":{"version":1}}"#,
    ];

    for raw in invalid_frames {
        let err = decode_event_frame(raw).expect_err("malformed event frame must fail");
        assert_eq!(err, FrameError::MalformedJson, "input was: {raw:?}");
    }
}

#[test]
fn command_version_mismatch_is_rejected() {
    for bad_version in [0u32, KERNEL_PROTOCOL_VERSION + 1, 99] {
        let envelope = FrameEnvelope {
            protocol: KernelProtocol {
                version: bad_version,
            },
            payload: ClientCommand::Resync { since_rev: 1 },
        };
        let raw = serde_json::to_string(&envelope).expect("envelope serializes");
        let err = decode_command_frame(&raw).expect_err("version mismatch must fail");
        assert_eq!(
            err,
            FrameError::VersionMismatch {
                expected: KERNEL_PROTOCOL_VERSION,
                actual: bad_version,
            }
        );
    }
}

#[test]
fn event_version_mismatch_is_rejected() {
    for bad_version in [0u32, KERNEL_PROTOCOL_VERSION + 1, 42] {
        let envelope = FrameEnvelope {
            protocol: KernelProtocol {
                version: bad_version,
            },
            payload: CoreEvent::HardwareKey(KeyCode::Back),
        };
        let raw = serde_json::to_string(&envelope).expect("envelope serializes");
        let err = decode_event_frame(&raw).expect_err("version mismatch must fail");
        assert_eq!(
            err,
            FrameError::VersionMismatch {
                expected: KERNEL_PROTOCOL_VERSION,
                actual: bad_version,
            }
        );
    }
}

#[test]
fn frame_size_guard_enforces_exact_boundary() {
    assert!(
        MAX_FRAME_BYTES >= 4096,
        "MAX_FRAME_BYTES must fit normal control frames"
    );
    let exact = "a".repeat(MAX_FRAME_BYTES);
    assert_eq!(validate_frame_size(&exact, MAX_FRAME_BYTES), Ok(()));

    let over = "a".repeat(MAX_FRAME_BYTES + 1);
    assert_eq!(
        validate_frame_size(&over, MAX_FRAME_BYTES),
        Err(FrameError::PayloadTooLarge {
            actual: MAX_FRAME_BYTES + 1,
            max: MAX_FRAME_BYTES,
        })
    );
}

#[test]
fn oversized_command_payload_is_rejected_on_encode_and_decode() {
    let huge_media_id = "m".repeat(MAX_FRAME_BYTES + 1);
    let cmd = ClientCommand::Play {
        media_id: huge_media_id,
        gen: PlaybackGen(1),
    };

    let encode_err = encode_command_frame(&cmd).expect_err("oversized command encode must fail");
    assert!(
        matches!(encode_err, FrameError::PayloadTooLarge { actual, max } if actual > max && max == MAX_FRAME_BYTES),
        "unexpected error: {encode_err:?}"
    );

    let raw = serde_json::to_string(&FrameEnvelope {
        protocol: KernelProtocol::v1(),
        payload: cmd,
    })
    .expect("raw json serializes");
    let decode_err = decode_command_frame(&raw).expect_err("oversized command decode must fail");
    assert_eq!(
        decode_err,
        FrameError::PayloadTooLarge {
            actual: raw.len(),
            max: MAX_FRAME_BYTES,
        }
    );
}

#[test]
fn oversized_event_payload_is_rejected_on_encode_and_decode() {
    let huge_message = "e".repeat(MAX_FRAME_BYTES + 1);
    let event = CoreEvent::Toast {
        kind: ToastKind::Info,
        message: huge_message,
    };

    let encode_err = encode_event_frame(&event).expect_err("oversized event encode must fail");
    assert!(
        matches!(encode_err, FrameError::PayloadTooLarge { actual, max } if actual > max && max == MAX_FRAME_BYTES),
        "unexpected error: {encode_err:?}"
    );

    let raw = serde_json::to_string(&FrameEnvelope {
        protocol: KernelProtocol::v1(),
        payload: event,
    })
    .expect("raw json serializes");
    let decode_err = decode_event_frame(&raw).expect_err("oversized event decode must fail");
    assert_eq!(
        decode_err,
        FrameError::PayloadTooLarge {
            actual: raw.len(),
            max: MAX_FRAME_BYTES,
        }
    );
}

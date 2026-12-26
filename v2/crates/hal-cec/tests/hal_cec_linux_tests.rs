//! Acceptance tests for Phase 2B `hal_cec` Linux `/dev/cec*` driver.
//!
//! Expected public API additions to `hal_cec`:
//!
//! ```rust
//! use std::path::PathBuf;
//! use contracts::common::KeyCode;
//! use crate::{CecError, CecInputPort};
//!
//! /// Parses a raw HDMI-CEC frame into a mapped [`KeyCode`].
//! ///
//! /// Only frames with at least 3 bytes and opcode `0x44` (User Control Pressed)
//! /// at index 1 are decoded, delegating `frame[2]` to [`map_cec_keycode`].
//! pub fn parse_cec_frame(frame: &[u8]) -> Option<KeyCode>;
//!
//! /// Linux `/dev/cec*` input adapter implementing [`CecInputPort`].
//! pub struct LinuxCecInput { /* ... */ }
//!
//! impl LinuxCecInput {
//!     /// Probes `device_path`, returning [`CecError::Unavailable`] when it does not exist.
//!     pub fn probe(device_path: impl Into<PathBuf>) -> Result<Self, CecError>;
//! }
//!
//! impl CecInputPort for LinuxCecInput {
//!     fn poll_key(&self) -> Result<Option<KeyCode>, CecError>;
//! }
//! ```

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use contracts::common::KeyCode;
use hal_cec::{parse_cec_frame, CecError, CecInputPort, LinuxCecInput};

fn assert_cec_input_port<T: CecInputPort + Send + Sync>() {}

fn unique_temp_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before unix epoch")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "zephyr-hal-cec-{label}-{}-{nanos}",
        std::process::id()
    ))
}

#[test]
fn linux_cec_input_satisfies_cec_input_port() {
    assert_cec_input_port::<LinuxCecInput>();
}

#[test]
fn parse_cec_frame_decodes_user_control_pressed_valid_keycodes() {
    let cases = [
        (0x00, KeyCode::Select),
        (0x01, KeyCode::Up),
        (0x02, KeyCode::Down),
        (0x03, KeyCode::Left),
        (0x04, KeyCode::Right),
        (0x09, KeyCode::Home),
        (0x0D, KeyCode::Back),
        (0x41, KeyCode::VolumeUp),
        (0x42, KeyCode::VolumeDown),
        (0x43, KeyCode::Mute),
        (0x44, KeyCode::PlayPause),
        (0x46, KeyCode::PlayPause),
    ];

    for (code, expected) in cases {
        let frame = [0x04, 0x44, code];
        assert_eq!(
            parse_cec_frame(&frame),
            Some(expected),
            "expected frame {frame:02X?} to decode to {expected:?}"
        );
    }

    // Extra payload bytes after the keycode must still decode frame[2].
    assert_eq!(
        parse_cec_frame(&[0x04, 0x44, 0x01, 0xAA]),
        Some(KeyCode::Up)
    );
}

#[test]
fn parse_cec_frame_returns_none_for_unknown_keycodes() {
    for unknown in [0x05, 0x1F, 0x7F, 0xFE, 0xFF] {
        let frame = [0x04, 0x44, unknown];
        assert_eq!(
            parse_cec_frame(&frame),
            None,
            "expected unknown CEC keycode 0x{unknown:02X} to map to None"
        );
    }
}

#[test]
fn parse_cec_frame_returns_none_for_short_frames() {
    assert_eq!(parse_cec_frame(&[]), None);
    assert_eq!(parse_cec_frame(&[0x04]), None);
    assert_eq!(parse_cec_frame(&[0x04, 0x44]), None);
}

#[test]
fn parse_cec_frame_returns_none_for_non_user_control_pressed_opcodes() {
    for opcode in [0x00, 0x36, 0x45, 0x83, 0x9E] {
        let frame = [0x04, opcode, 0x00];
        assert_eq!(
            parse_cec_frame(&frame),
            None,
            "expected non-0x44 opcode 0x{opcode:02X} to return None"
        );
    }
}

#[test]
fn linux_cec_input_probe_missing_path_returns_unavailable() {
    let missing = unique_temp_path("missing");
    assert!(!missing.exists(), "expected test path to not exist");

    match LinuxCecInput::probe(&missing) {
        Err(CecError::Unavailable { reason }) => {
            assert!(
                !reason.is_empty(),
                "expected non-empty unavailable reason for missing path"
            );
        }
        other => panic!(
            "expected Err(CecError::Unavailable {{ .. }}) for missing path {missing:?}, got {other:?}"
        ),
    }
}

#[test]
fn linux_cec_input_probe_existing_temp_path_returns_ok() {
    let path = unique_temp_path("exists");
    fs::File::create(&path).expect("failed to create temp file");

    let result = LinuxCecInput::probe(&path);
    let _ = fs::remove_file(&path);

    assert!(
        result.is_ok(),
        "expected LinuxCecInput::probe to return Ok for existing temp path, got {result:?}"
    );
}
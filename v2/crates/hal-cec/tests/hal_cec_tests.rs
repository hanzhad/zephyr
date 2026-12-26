//! Acceptance tests for `hal_cec` typed HDMI-CEC keycode mapping and fake input backend.
//!
//! Expected public API of `hal_cec`:
//!
//! ```rust
//! use contracts::common::KeyCode;
//!
//! /// Maps an HDMI-CEC User Control Code byte to a canonical [`KeyCode`].
//! ///
//! /// Standard HDMI-CEC User Control Codes:
//! /// - `0x00` -> `Some(KeyCode::Select)`
//! /// - `0x01` -> `Some(KeyCode::Up)`
//! /// - `0x02` -> `Some(KeyCode::Down)`
//! /// - `0x03` -> `Some(KeyCode::Left)`
//! /// - `0x04` -> `Some(KeyCode::Right)`
//! /// - `0x09` -> `Some(KeyCode::Home)` (Root Menu)
//! /// - `0x0D` -> `Some(KeyCode::Back)` (Exit)
//! /// - `0x41` -> `Some(KeyCode::VolumeUp)`
//! /// - `0x42` -> `Some(KeyCode::VolumeDown)`
//! /// - `0x43` -> `Some(KeyCode::Mute)`
//! /// - `0x44` -> `Some(KeyCode::PlayPause)` (Play)
//! /// - `0x46` -> `Some(KeyCode::PlayPause)` (Pause)
//! /// - all other codes -> `None`
//! pub fn map_cec_keycode(code: u8) -> Option<KeyCode>;
//!
//! #[derive(Clone, Debug, PartialEq, Eq)]
//! pub enum CecError {
//!     Unavailable { reason: String },
//!     Io { reason: String },
//! }
//!
//! pub trait CecInputPort: Send + Sync {
//!     /// Returns the next mapped CEC remote keypress, `Ok(None)` if no key is pending,
//!     /// or `Err(CecError::Unavailable { .. })` when `/dev/cec*` is absent.
//!     fn poll_key(&self) -> Result<Option<KeyCode>, CecError>;
//! }
//!
//! pub struct FakeCecInput { /* ... */ }
//!
//! impl FakeCecInput {
//!     pub fn new() -> Self;
//!     pub fn with_raw_events(events: impl IntoIterator<Item = u8>) -> Self;
//!     pub fn push_raw_event(&self, code: u8);
//!     pub fn push_key(&self, key: KeyCode);
//!     pub fn unavailable(reason: impl Into<String>) -> Self;
//! }
//! ```

use contracts::common::KeyCode;
use hal_cec::{map_cec_keycode, CecError, CecInputPort, FakeCecInput};

fn assert_cec_input_port<T: CecInputPort + Send + Sync>() {}

#[test]
fn fake_cec_input_satisfies_cec_input_port() {
    assert_cec_input_port::<FakeCecInput>();
}

#[test]
fn map_cec_keycode_navigation_and_system_keys() {
    assert_eq!(map_cec_keycode(0x00), Some(KeyCode::Select));
    assert_eq!(map_cec_keycode(0x01), Some(KeyCode::Up));
    assert_eq!(map_cec_keycode(0x02), Some(KeyCode::Down));
    assert_eq!(map_cec_keycode(0x03), Some(KeyCode::Left));
    assert_eq!(map_cec_keycode(0x04), Some(KeyCode::Right));
    assert_eq!(map_cec_keycode(0x09), Some(KeyCode::Home));
    assert_eq!(map_cec_keycode(0x0D), Some(KeyCode::Back));
}

#[test]
fn map_cec_keycode_media_and_volume_keys() {
    assert_eq!(map_cec_keycode(0x41), Some(KeyCode::VolumeUp));
    assert_eq!(map_cec_keycode(0x42), Some(KeyCode::VolumeDown));
    assert_eq!(map_cec_keycode(0x43), Some(KeyCode::Mute));
    assert_eq!(map_cec_keycode(0x44), Some(KeyCode::PlayPause));
    assert_eq!(map_cec_keycode(0x46), Some(KeyCode::PlayPause));
}

#[test]
fn map_cec_keycode_unknown_returns_none() {
    for unknown in [0x05, 0x1F, 0x7F, 0xFE, 0xFF] {
        assert_eq!(
            map_cec_keycode(unknown),
            None,
            "expected unknown CEC code 0x{unknown:02X} to map to None"
        );
    }
}

#[test]
fn fake_cec_input_empty_returns_none() {
    let input = FakeCecInput::new();
    assert_eq!(input.poll_key(), Ok(None));
}

#[test]
fn fake_cec_input_polls_mapped_raw_events_in_fifo_order() {
    // Unknown codes (0xFF, 0x7F) must be skipped without blocking subsequent mapped keys.
    let input = FakeCecInput::with_raw_events([0x01, 0xFF, 0x00, 0x7F, 0x0D]);

    assert_eq!(input.poll_key(), Ok(Some(KeyCode::Up)));
    assert_eq!(input.poll_key(), Ok(Some(KeyCode::Select)));
    assert_eq!(input.poll_key(), Ok(Some(KeyCode::Back)));
    assert_eq!(input.poll_key(), Ok(None));
}

#[test]
fn fake_cec_input_push_key_and_push_raw_event_fifo() {
    let input = FakeCecInput::new();
    input.push_raw_event(0x41);
    input.push_key(KeyCode::Home);
    input.push_raw_event(0xFE);
    input.push_raw_event(0x43);

    assert_eq!(input.poll_key(), Ok(Some(KeyCode::VolumeUp)));
    assert_eq!(input.poll_key(), Ok(Some(KeyCode::Home)));
    assert_eq!(input.poll_key(), Ok(Some(KeyCode::Mute)));
    assert_eq!(input.poll_key(), Ok(None));
}

#[test]
fn fake_cec_input_unavailable_returns_unavailable_error() {
    let input = FakeCecInput::unavailable("no /dev/cec0");

    match input.poll_key() {
        Err(CecError::Unavailable { reason }) => {
            assert!(
                reason.contains("no /dev/cec0"),
                "expected reason to contain 'no /dev/cec0', got {reason:?}"
            );
        }
        other => panic!("expected CecError::Unavailable, got {other:?}"),
    }
}

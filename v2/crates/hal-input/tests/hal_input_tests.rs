//! Acceptance tests for `hal_input` typed `evdev` keycode mapping and fake backend.
//!
//! Expected public API of `hal_input`:
//!
//! ```rust
//! use contracts::common::KeyCode;
//!
//! pub fn map_evdev_keycode(code: u16) -> Option<KeyCode>;
//!
//! pub trait EvdevInputPort: Send + Sync {
//!     fn next_key(&self) -> Option<KeyCode>;
//! }
//!
//! pub struct FakeEvdevInput { /* ... */ }
//!
//! impl FakeEvdevInput {
//!     pub fn new() -> Self;
//!     pub fn with_raw_codes(codes: impl IntoIterator<Item = u16>) -> Self;
//!     pub fn push_raw_code(&self, code: u16);
//! }
//!
//! impl EvdevInputPort for FakeEvdevInput {
//!     fn next_key(&self) -> Option<KeyCode>;
//! }
//! ```

use contracts::common::KeyCode;
use hal_input::{map_evdev_keycode, EvdevInputPort, FakeEvdevInput};

// Standard Linux `evdev` keycodes from `<linux/input-event-codes.h>`.
const KEY_ENTER: u16 = 28;
const KEY_HOME: u16 = 102;
const KEY_UP: u16 = 103;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;
const KEY_DOWN: u16 = 108;
const KEY_MUTE: u16 = 113;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
const KEY_BACK: u16 = 158;
const KEY_PLAYPAUSE: u16 = 164;

fn assert_input_port<T: EvdevInputPort + Send + Sync>() {}

#[test]
fn fake_evdev_input_satisfies_input_port_trait() {
    assert_input_port::<FakeEvdevInput>();

    let fake = FakeEvdevInput::new();
    let port: &dyn EvdevInputPort = &fake;
    assert_eq!(port.next_key(), None);
}

#[test]
fn map_evdev_keycode_maps_all_canonical_keycodes() {
    let cases = [
        (KEY_UP, KeyCode::Up),
        (KEY_DOWN, KeyCode::Down),
        (KEY_LEFT, KeyCode::Left),
        (KEY_RIGHT, KeyCode::Right),
        (KEY_ENTER, KeyCode::Select),
        (KEY_BACK, KeyCode::Back),
        (KEY_HOME, KeyCode::Home),
        (KEY_PLAYPAUSE, KeyCode::PlayPause),
        (KEY_VOLUMEUP, KeyCode::VolumeUp),
        (KEY_VOLUMEDOWN, KeyCode::VolumeDown),
        (KEY_MUTE, KeyCode::Mute),
    ];

    for (raw, expected) in cases {
        assert_eq!(
            map_evdev_keycode(raw),
            Some(expected),
            "raw evdev keycode {raw} should map to {expected:?}"
        );
    }
}

#[test]
fn map_evdev_keycode_returns_none_for_unknown_codes() {
    for unknown in [0u16, 42, 999, u16::MAX] {
        assert_eq!(
            map_evdev_keycode(unknown),
            None,
            "unknown raw evdev keycode {unknown} should map to None"
        );
    }
}

#[test]
fn fake_evdev_input_yields_mapped_keys_in_fifo_order_and_skips_unknowns() {
    let fake = FakeEvdevInput::with_raw_codes([
        999,
        KEY_UP,
        0,
        KEY_RIGHT,
        KEY_ENTER,
        42,
        KEY_BACK,
    ]);

    assert_eq!(fake.next_key(), Some(KeyCode::Up));
    assert_eq!(fake.next_key(), Some(KeyCode::Right));
    assert_eq!(fake.next_key(), Some(KeyCode::Select));
    assert_eq!(fake.next_key(), Some(KeyCode::Back));
    assert_eq!(fake.next_key(), None);
}

#[test]
fn fake_evdev_input_push_raw_code_appends_and_returns_none_when_drained() {
    let fake = FakeEvdevInput::new();
    assert_eq!(fake.next_key(), None);

    fake.push_raw_code(KEY_HOME);
    fake.push_raw_code(KEY_PLAYPAUSE);
    fake.push_raw_code(u16::MAX);
    fake.push_raw_code(KEY_VOLUMEUP);
    fake.push_raw_code(KEY_VOLUMEDOWN);
    fake.push_raw_code(KEY_MUTE);

    assert_eq!(fake.next_key(), Some(KeyCode::Home));
    assert_eq!(fake.next_key(), Some(KeyCode::PlayPause));
    assert_eq!(fake.next_key(), Some(KeyCode::VolumeUp));
    assert_eq!(fake.next_key(), Some(KeyCode::VolumeDown));
    assert_eq!(fake.next_key(), Some(KeyCode::Mute));
    assert_eq!(fake.next_key(), None);
}

//! Acceptance tests for `hal_input` Linux 64-bit `evdev` event parsing and file-backed reader.
//!
//! Expected public API additions to `hal_input`:
//!
//! ```rust
//! use std::path::Path;
//! use contracts::common::KeyCode;
//!
//! /// Parses a 24-byte Linux 64-bit `struct input_event` record.
//! /// Returns `Some(key)` only for `EV_KEY` (1) key-down (`value == 1`) events
//! /// whose keycode maps via `map_evdev_keycode`.
//! pub fn parse_evdev_event(bytes: &[u8; 24]) -> Option<KeyCode>;
//!
//! pub struct LinuxEvdevInput { /* ... */ }
//!
//! impl LinuxEvdevInput {
//!     pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self>;
//! }
//!
//! impl EvdevInputPort for LinuxEvdevInput {
//!     fn next_key(&self) -> Option<KeyCode>;
//! }
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use contracts::common::KeyCode;
use hal_input::{parse_evdev_event, EvdevInputPort, LinuxEvdevInput};

// Standard Linux `evdev` event types from `<linux/input-event-codes.h>`.
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const EV_MSC: u16 = 4;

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

const KEY_VALUE_RELEASE: i32 = 0;
const KEY_VALUE_PRESS: i32 = 1;
const KEY_VALUE_REPEAT: i32 = 2;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn encode_input_event(tv_sec: i64, tv_usec: i64, event_type: u16, code: u16, value: i32) -> [u8; 24] {
    let mut buf = [0u8; 24];
    buf[0..8].copy_from_slice(&tv_sec.to_le_bytes());
    buf[8..16].copy_from_slice(&tv_usec.to_le_bytes());
    buf[16..18].copy_from_slice(&event_type.to_le_bytes());
    buf[18..20].copy_from_slice(&code.to_le_bytes());
    buf[20..24].copy_from_slice(&value.to_le_bytes());
    buf
}

fn temp_event_path(label: &str) -> PathBuf {
    let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "zephyr_hal_input_linux_{label}_{}_{id}.evdev",
        std::process::id()
    ))
}

struct TempEventFile {
    path: PathBuf,
}

impl TempEventFile {
    fn write_bytes(label: &str, bytes: &[u8]) -> Self {
        let path = temp_event_path(label);
        fs::write(&path, bytes).expect("write temp evdev event file");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempEventFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn assert_input_port<T: EvdevInputPort + Send + Sync>() {}

#[test]
fn linux_evdev_input_satisfies_input_port_trait() {
    assert_input_port::<LinuxEvdevInput>();
}

#[test]
fn parse_evdev_event_maps_key_down_events() {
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

    for (code, expected) in cases {
        let raw = encode_input_event(0, 0, EV_KEY, code, KEY_VALUE_PRESS);
        assert_eq!(
            parse_evdev_event(&raw),
            Some(expected),
            "EV_KEY key-down code {code} should map to {expected:?}"
        );
    }
}

#[test]
fn parse_evdev_event_ignores_key_up_and_autorepeat() {
    for value in [KEY_VALUE_RELEASE, KEY_VALUE_REPEAT, -1, 3] {
        let raw = encode_input_event(10, 200, EV_KEY, KEY_ENTER, value);
        assert_eq!(
            parse_evdev_event(&raw),
            None,
            "EV_KEY with value {value} should be ignored"
        );
    }
}

#[test]
fn parse_evdev_event_ignores_non_ev_key_types() {
    for event_type in [EV_SYN, EV_REL, EV_ABS, EV_MSC, 0x0012] {
        let raw = encode_input_event(0, 0, event_type, KEY_UP, KEY_VALUE_PRESS);
        assert_eq!(
            parse_evdev_event(&raw),
            None,
            "non-EV_KEY type {event_type} should be ignored"
        );
    }
}

#[test]
fn parse_evdev_event_ignores_unknown_keycodes_and_timestamps() {
    for unknown in [0u16, 42, 999, u16::MAX] {
        let raw = encode_input_event(1_700_000_000, 999_999, EV_KEY, unknown, KEY_VALUE_PRESS);
        assert_eq!(
            parse_evdev_event(&raw),
            None,
            "unknown EV_KEY code {unknown} should return None"
        );
    }

    let valid = encode_input_event(1_700_000_000, 123_456, EV_KEY, KEY_PLAYPAUSE, KEY_VALUE_PRESS);
    assert_eq!(parse_evdev_event(&valid), Some(KeyCode::PlayPause));
}

#[test]
fn linux_evdev_input_reads_sequential_records_and_returns_none_at_eof() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&encode_input_event(1, 0, EV_SYN, 0, 0));
    bytes.extend_from_slice(&encode_input_event(1, 10, EV_KEY, KEY_UP, KEY_VALUE_RELEASE));
    bytes.extend_from_slice(&encode_input_event(1, 20, EV_KEY, KEY_UP, KEY_VALUE_PRESS));
    bytes.extend_from_slice(&encode_input_event(1, 30, EV_KEY, KEY_UP, KEY_VALUE_REPEAT));
    bytes.extend_from_slice(&encode_input_event(1, 40, EV_REL, KEY_RIGHT, KEY_VALUE_PRESS));
    bytes.extend_from_slice(&encode_input_event(1, 50, EV_KEY, 999, KEY_VALUE_PRESS));
    bytes.extend_from_slice(&encode_input_event(1, 60, EV_KEY, KEY_ENTER, KEY_VALUE_PRESS));
    bytes.extend_from_slice(&encode_input_event(1, 70, EV_KEY, KEY_BACK, KEY_VALUE_PRESS));

    let file = TempEventFile::write_bytes("sequential", &bytes);
    let input = LinuxEvdevInput::open(file.path()).expect("open temp evdev file");
    let port: &dyn EvdevInputPort = &input;

    assert_eq!(port.next_key(), Some(KeyCode::Up));
    assert_eq!(port.next_key(), Some(KeyCode::Select));
    assert_eq!(port.next_key(), Some(KeyCode::Back));
    assert_eq!(port.next_key(), None);
    assert_eq!(port.next_key(), None);
}

#[test]
fn linux_evdev_input_handles_empty_file_and_trailing_truncated_record() {
    let empty = TempEventFile::write_bytes("empty", &[]);
    let empty_input = LinuxEvdevInput::open(empty.path()).expect("open empty temp evdev file");
    assert_eq!(empty_input.next_key(), None);

    let mut partial = Vec::new();
    partial.extend_from_slice(&encode_input_event(2, 0, EV_KEY, KEY_HOME, KEY_VALUE_PRESS));
    partial.extend_from_slice(&[0xAAu8; 10]);

    let truncated = TempEventFile::write_bytes("truncated", &partial);
    let truncated_input =
        LinuxEvdevInput::open(truncated.path()).expect("open truncated temp evdev file");
    assert_eq!(truncated_input.next_key(), Some(KeyCode::Home));
    assert_eq!(truncated_input.next_key(), None);
}

#[test]
fn linux_evdev_input_open_returns_error_on_missing_path() {
    let missing = temp_event_path("does_not_exist");
    let _ = fs::remove_file(&missing);
    assert!(
        LinuxEvdevInput::open(&missing).is_err(),
        "opening missing path {missing:?} should fail"
    );
}

//! Pure-`std` Linux 64-bit `evdev` binary event parser and file-backed input reader.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use contracts::common::KeyCode;

use crate::{map_evdev_keycode, EvdevInputPort};

/// Size of a 64-bit Linux `struct input_event` record in bytes.
pub const EVDEV_EVENT_SIZE: usize = 24;

// Standard Linux `evdev` event type and key value constants from `<linux/input-event-codes.h>`.
const EV_KEY: u16 = 1;
const KEY_VALUE_PRESS: i32 = 1;

/// Parses a 24-byte Linux 64-bit `struct input_event` record.
///
/// Returns `Some(key)` only for `EV_KEY` (1) key-down (`value == 1`) events
/// whose keycode maps via [`map_evdev_keycode`].
pub fn parse_evdev_event(bytes: &[u8; EVDEV_EVENT_SIZE]) -> Option<KeyCode> {
    let event_type = u16::from_le_bytes([bytes[16], bytes[17]]);
    if event_type != EV_KEY {
        return None;
    }
    let value = i32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if value != KEY_VALUE_PRESS {
        return None;
    }
    let code = u16::from_le_bytes([bytes[18], bytes[19]]);
    map_evdev_keycode(code)
}

/// File-backed Linux `evdev` implementation of [`EvdevInputPort`].
///
/// Reads sequential 24-byte 64-bit `struct input_event` records from a file or
/// device node, skipping non-key, key-up, repeat, and unmapped events.
#[derive(Debug)]
pub struct LinuxEvdevInput {
    file: Mutex<File>,
}

impl LinuxEvdevInput {
    /// Opens an `evdev` event file or character device path for reading.
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let file = File::open(path)?;
        Ok(Self {
            file: Mutex::new(file),
        })
    }
}

impl EvdevInputPort for LinuxEvdevInput {
    fn next_key(&self) -> Option<KeyCode> {
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        let mut buf = [0u8; EVDEV_EVENT_SIZE];
        loop {
            if file.read_exact(&mut buf).is_err() {
                return None;
            }
            if let Some(key) = parse_evdev_event(&buf) {
                return Some(key);
            }
        }
    }
}

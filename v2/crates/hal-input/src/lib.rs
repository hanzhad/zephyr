//! Linux `evdev` keycode mapping and input port adapter.

use std::collections::VecDeque;
use std::sync::Mutex;

use contracts::common::KeyCode;

mod linux;

pub use linux::{parse_evdev_event, LinuxEvdevInput};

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

/// Maps a raw Linux `evdev` keycode to a canonical [`KeyCode`].
///
/// Returns `None` for unknown or unmapped keycodes.
pub fn map_evdev_keycode(code: u16) -> Option<KeyCode> {
    match code {
        KEY_UP => Some(KeyCode::Up),
        KEY_DOWN => Some(KeyCode::Down),
        KEY_LEFT => Some(KeyCode::Left),
        KEY_RIGHT => Some(KeyCode::Right),
        KEY_ENTER => Some(KeyCode::Select),
        KEY_BACK => Some(KeyCode::Back),
        KEY_HOME => Some(KeyCode::Home),
        KEY_PLAYPAUSE => Some(KeyCode::PlayPause),
        KEY_VOLUMEUP => Some(KeyCode::VolumeUp),
        KEY_VOLUMEDOWN => Some(KeyCode::VolumeDown),
        KEY_MUTE => Some(KeyCode::Mute),
        _ => None,
    }
}

/// Port for reading canonical key events from an `evdev` input backend.
pub trait EvdevInputPort: Send + Sync {
    /// Returns the next mapped [`KeyCode`], or `None` if no key event is available.
    fn next_key(&self) -> Option<KeyCode>;
}

/// In-memory FIFO fake implementation of [`EvdevInputPort`] backed by raw `evdev` keycodes.
#[derive(Debug, Default)]
pub struct FakeEvdevInput {
    queue: Mutex<VecDeque<KeyCode>>,
}

impl FakeEvdevInput {
    /// Creates an empty [`FakeEvdevInput`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`FakeEvdevInput`] pre-populated with raw `evdev` keycodes.
    ///
    /// Unknown keycodes are ignored; mapped keycodes are yielded in FIFO order.
    pub fn with_raw_codes(codes: impl IntoIterator<Item = u16>) -> Self {
        let queue = codes.into_iter().filter_map(map_evdev_keycode).collect();
        Self {
            queue: Mutex::new(queue),
        }
    }

    /// Appends a raw `evdev` keycode to the queue.
    ///
    /// Unknown keycodes are ignored.
    pub fn push_raw_code(&self, code: u16) {
        if let Some(key) = map_evdev_keycode(code) {
            self.queue.lock().unwrap_or_else(|e| e.into_inner()).push_back(key);
        }
    }
}

impl EvdevInputPort for FakeEvdevInput {
    fn next_key(&self) -> Option<KeyCode> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }
}

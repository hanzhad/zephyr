//! Linux `evdev` keycode mapping and input port adapter.

use std::collections::VecDeque;
use std::sync::Mutex;

use contracts::common::KeyCode;

mod linux;

pub use linux::{
    classify_evdev_io_error, decode_evdev_event, discover_event_paths, parse_evdev_event,
    EvdevEvent, EvdevIoAction, EvdevKeyState, LinuxEvdevInput, EVDEV_EVENT_SIZE,
};
#[cfg(target_os = "linux")]
pub use linux::O_NONBLOCK_FLAG;

// Standard Linux `evdev` keycodes from `<linux/input-event-codes.h>`.
const KEY_ESC: u16 = 1;
const KEY_ENTER: u16 = 28;
const KEY_SPACE: u16 = 57;
const KEY_KPENTER: u16 = 96;
const KEY_HOME: u16 = 102;
const KEY_UP: u16 = 103;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;
const KEY_DOWN: u16 = 108;
const KEY_MUTE: u16 = 113;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
const KEY_PAUSE: u16 = 119;
const KEY_MENU: u16 = 139;
const KEY_BACK: u16 = 158;
const KEY_PLAYPAUSE: u16 = 164;
const KEY_HOMEPAGE: u16 = 172;
const KEY_EXIT: u16 = 174;
const KEY_PLAY: u16 = 207;
const KEY_OK: u16 = 352;
const KEY_SELECT: u16 = 353;

/// Maps a raw Linux `evdev` keycode to a canonical [`KeyCode`].
///
/// Returns `None` for unknown or unmapped keycodes.
pub fn map_evdev_keycode(code: u16) -> Option<KeyCode> {
    match code {
        KEY_UP => Some(KeyCode::Up),
        KEY_DOWN => Some(KeyCode::Down),
        KEY_LEFT => Some(KeyCode::Left),
        KEY_RIGHT => Some(KeyCode::Right),
        KEY_ENTER | KEY_KPENTER | KEY_OK | KEY_SELECT => Some(KeyCode::Select),
        KEY_BACK | KEY_ESC | KEY_EXIT => Some(KeyCode::Back),
        KEY_HOME | KEY_HOMEPAGE | KEY_MENU => Some(KeyCode::Home),
        KEY_PLAYPAUSE | KEY_SPACE | KEY_PLAY | KEY_PAUSE => Some(KeyCode::PlayPause),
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

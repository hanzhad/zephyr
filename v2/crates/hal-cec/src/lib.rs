//! Typed HDMI-CEC keycode mapping, port trait, and fake input backend.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Mutex;

use contracts::common::KeyCode;

mod linux;

#[cfg(target_os = "linux")]
pub use linux::LinuxCecFdApi;
pub use linux::{
    parse_cec_frame, CecFdApi, CecMsg, CecReceiveError, LinuxCecInput, CEC_IOCTL_RECEIVE,
    CEC_IOCTL_S_MODE, CEC_MODE_FOLLOWER, CEC_MODE_INITIATOR, CEC_MODE_INITIATOR_FOLLOWER,
    CEC_OPEN_FLAGS_RDWR_NONBLOCK, DEFAULT_CEC_DEVICE,
};

/// Maps an HDMI-CEC User Control Code byte to a canonical [`KeyCode`].
///
/// Standard HDMI-CEC User Control Codes:
/// - `0x00` -> `Some(KeyCode::Select)`
/// - `0x01` -> `Some(KeyCode::Up)`
/// - `0x02` -> `Some(KeyCode::Down)`
/// - `0x03` -> `Some(KeyCode::Left)`
/// - `0x04` -> `Some(KeyCode::Right)`
/// - `0x09` -> `Some(KeyCode::Home)` (Root Menu)
/// - `0x0D` -> `Some(KeyCode::Back)` (Exit)
/// - `0x41` -> `Some(KeyCode::VolumeUp)`
/// - `0x42` -> `Some(KeyCode::VolumeDown)`
/// - `0x43` -> `Some(KeyCode::Mute)`
/// - `0x44` -> `Some(KeyCode::PlayPause)` (Play)
/// - `0x46` -> `Some(KeyCode::PlayPause)` (Pause)
/// - all other codes -> `None`
pub fn map_cec_keycode(code: u8) -> Option<KeyCode> {
    match code {
        0x00 => Some(KeyCode::Select),
        0x01 => Some(KeyCode::Up),
        0x02 => Some(KeyCode::Down),
        0x03 => Some(KeyCode::Left),
        0x04 => Some(KeyCode::Right),
        0x09 => Some(KeyCode::Home),
        0x0D => Some(KeyCode::Back),
        0x41 => Some(KeyCode::VolumeUp),
        0x42 => Some(KeyCode::VolumeDown),
        0x43 => Some(KeyCode::Mute),
        0x44 | 0x46 => Some(KeyCode::PlayPause),
        _ => None,
    }
}

/// Errors returned by a [`CecInputPort`] implementation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CecError {
    Unavailable { reason: String },
    Io { reason: String },
}

impl fmt::Display for CecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable { reason } => write!(f, "CEC device unavailable: {reason}"),
            Self::Io { reason } => write!(f, "CEC I/O error: {reason}"),
        }
    }
}

impl std::error::Error for CecError {}

/// Port for polling mapped HDMI-CEC remote keypresses.
pub trait CecInputPort: Send + Sync {
    /// Returns the next mapped CEC remote keypress, `Ok(None)` if no key is pending,
    /// or `Err(CecError::Unavailable { .. })` when `/dev/cec*` is absent.
    fn poll_key(&self) -> Result<Option<KeyCode>, CecError>;
}

enum FakeCecEvent {
    Raw(u8),
    Key(KeyCode),
}

/// In-memory FIFO fake implementation of [`CecInputPort`] for tests and simulators.
#[derive(Default)]
pub struct FakeCecInput {
    queue: Mutex<VecDeque<FakeCecEvent>>,
    unavailable_reason: Option<String>,
}

impl FakeCecInput {
    /// Creates an empty [`FakeCecInput`] backend.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`FakeCecInput`] preloaded with raw HDMI-CEC User Control Code bytes.
    pub fn with_raw_events(events: impl IntoIterator<Item = u8>) -> Self {
        let queue = events.into_iter().map(FakeCecEvent::Raw).collect();
        Self {
            queue: Mutex::new(queue),
            unavailable_reason: None,
        }
    }

    /// Enqueues a raw HDMI-CEC User Control Code byte.
    pub fn push_raw_event(&self, code: u8) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.push_back(FakeCecEvent::Raw(code));
    }

    /// Enqueues an already-mapped [`KeyCode`].
    pub fn push_key(&self, key: KeyCode) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.push_back(FakeCecEvent::Key(key));
    }

    /// Creates a [`FakeCecInput`] that always returns [`CecError::Unavailable`].
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            unavailable_reason: Some(reason.into()),
        }
    }
}

impl CecInputPort for FakeCecInput {
    fn poll_key(&self) -> Result<Option<KeyCode>, CecError> {
        if let Some(ref reason) = self.unavailable_reason {
            return Err(CecError::Unavailable {
                reason: reason.clone(),
            });
        }

        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        while let Some(event) = queue.pop_front() {
            match event {
                FakeCecEvent::Key(key) => return Ok(Some(key)),
                FakeCecEvent::Raw(code) => {
                    if let Some(key) = map_cec_keycode(code) {
                        return Ok(Some(key));
                    }
                }
            }
        }
        Ok(None)
    }
}

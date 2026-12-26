//! Pure-`std` Linux 64-bit `evdev` decoder and non-blocking multi-device reader.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use contracts::common::KeyCode;

use crate::{map_evdev_keycode, EvdevInputPort};

/// Size of a 64-bit Linux `struct input_event` record in bytes.
pub const EVDEV_EVENT_SIZE: usize = 24;

const DEFAULT_INPUT_DIR: &str = "/dev/input";
const EV_KEY: u16 = 1;
const KEY_VALUE_RELEASE: i32 = 0;
const KEY_VALUE_PRESS: i32 = 1;
const KEY_VALUE_REPEAT: i32 = 2;
const ENODEV_ERRNO: i32 = 19;
#[cfg(target_os = "linux")]
pub const O_NONBLOCK_FLAG: i32 = libc::O_NONBLOCK;

/// Key state encoded in a Linux `evdev` `EV_KEY` event `value` field.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EvdevKeyState {
    Release,
    Press,
    Repeat,
}

/// Decoded 64-bit Linux `input_event` record for a mapped `EV_KEY` event.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct EvdevEvent {
    pub key: KeyCode,
    pub state: EvdevKeyState,
}

/// Recovery action for an I/O error returned while reading an `evdev` node.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EvdevIoAction {
    WouldBlock,
    Retry,
    DeviceRemoved,
    Fatal,
}

/// Decodes a 24-byte Linux 64-bit `struct input_event` record.
pub fn decode_evdev_event(bytes: &[u8; EVDEV_EVENT_SIZE]) -> Option<EvdevEvent> {
    let event_type = u16::from_le_bytes([bytes[16], bytes[17]]);
    if event_type != EV_KEY {
        return None;
    }
    let value = i32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    let state = match value {
        KEY_VALUE_RELEASE => EvdevKeyState::Release,
        KEY_VALUE_PRESS => EvdevKeyState::Press,
        KEY_VALUE_REPEAT => EvdevKeyState::Repeat,
        _ => return None,
    };
    let code = u16::from_le_bytes([bytes[18], bytes[19]]);
    let key = map_evdev_keycode(code)?;
    Some(EvdevEvent { key, state })
}

/// Parses a 24-byte Linux 64-bit `struct input_event` record for key-down events only.
pub fn parse_evdev_event(bytes: &[u8; EVDEV_EVENT_SIZE]) -> Option<KeyCode> {
    match decode_evdev_event(bytes)? {
        EvdevEvent {
            key,
            state: EvdevKeyState::Press,
        } => Some(key),
        _ => None,
    }
}

/// Classifies an `evdev` read error into a recovery action.
pub fn classify_evdev_io_error(err: &io::Error) -> EvdevIoAction {
    if err.kind() == ErrorKind::WouldBlock {
        return EvdevIoAction::WouldBlock;
    }
    if err.kind() == ErrorKind::Interrupted {
        return EvdevIoAction::Retry;
    }
    if err.raw_os_error() == Some(ENODEV_ERRNO) {
        return EvdevIoAction::DeviceRemoved;
    }
    EvdevIoAction::Fatal
}

/// Discovers `event<N>` device paths under `dir`, sorted numerically.
pub fn discover_event_paths(dir: impl AsRef<Path>) -> io::Result<Vec<PathBuf>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let Some(suffix) = name_str.strip_prefix("event") else {
            continue;
        };
        if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(index) = suffix.parse::<u64>() else {
            continue;
        };
        let path = entry.path();
        if path.is_dir() {
            continue;
        }
        entries.push((index, path));
    }
    entries.sort_by_key(|(idx, _)| *idx);
    Ok(entries.into_iter().map(|(_, path)| path).collect())
}

fn open_nonblocking(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(O_NONBLOCK_FLAG);
    }
    opts.open(path)
}

struct EvdevDevice {
    path: PathBuf,
    reader: Box<dyn Read + Send>,
    buf: [u8; EVDEV_EVENT_SIZE],
    filled: usize,
}

/// Non-blocking multi-device Linux `evdev` implementation of [`EvdevInputPort`].
pub struct LinuxEvdevInput {
    devices: Mutex<Vec<EvdevDevice>>,
}

impl fmt::Debug for LinuxEvdevInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let paths = self.device_paths();
        f.debug_struct("LinuxEvdevInput")
            .field("devices", &paths)
            .finish()
    }
}

impl LinuxEvdevInput {
    /// Opens a single `evdev` event file or character device in non-blocking mode.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        let file = open_nonblocking(&path)?;
        Ok(Self::open_readers(vec![(path, Box::new(file))]))
    }

    /// Discovers and opens all readable `event<N>` devices in `dir` with `O_NONBLOCK`.
    pub fn open_dir(dir: impl AsRef<Path>) -> io::Result<Self> {
        let mut readers: Vec<(PathBuf, Box<dyn Read + Send>)> = Vec::new();
        for path in discover_event_paths(dir)? {
            match open_nonblocking(&path) {
                Ok(file) => readers.push((path, Box::new(file))),
                Err(err)
                    if matches!(
                        err.kind(),
                        ErrorKind::PermissionDenied | ErrorKind::NotFound
                    ) || err.raw_os_error() == Some(ENODEV_ERRNO) =>
                {
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
        Ok(Self::open_readers(readers))
    }

    /// Discovers and opens all readable `event<N>` devices under `/dev/input`.
    pub fn open_default() -> io::Result<Self> {
        Self::open_dir(DEFAULT_INPUT_DIR)
    }

    /// Wraps pre-opened `(path, reader)` pairs as a [`LinuxEvdevInput`] instance.
    pub fn open_readers(readers: Vec<(PathBuf, Box<dyn Read + Send>)>) -> Self {
        let devices = readers
            .into_iter()
            .map(|(path, reader)| EvdevDevice {
                path,
                reader,
                buf: [0u8; EVDEV_EVENT_SIZE],
                filled: 0,
            })
            .collect();
        Self {
            devices: Mutex::new(devices),
        }
    }

    /// Returns the number of currently active `evdev` devices.
    pub fn open_device_count(&self) -> usize {
        self.devices.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Returns the paths of all currently active `evdev` devices.
    pub fn device_paths(&self) -> Vec<PathBuf> {
        self.devices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|d| d.path.clone())
            .collect()
    }
}

impl EvdevInputPort for LinuxEvdevInput {
    fn next_key(&self) -> Option<KeyCode> {
        let mut devices = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        let mut idx = 0;
        while idx < devices.len() {
            let mut remove = false;
            let key = {
                let dev = &mut devices[idx];
                loop {
                    match dev.reader.read(&mut dev.buf[dev.filled..]) {
                        Ok(0) => break None,
                        Ok(n) => {
                            dev.filled += n;
                            if dev.filled == EVDEV_EVENT_SIZE {
                                dev.filled = 0;
                                if let Some(key) = parse_evdev_event(&dev.buf) {
                                    break Some(key);
                                }
                            }
                        }
                        Err(err) => match classify_evdev_io_error(&err) {
                            EvdevIoAction::Retry => continue,
                            EvdevIoAction::DeviceRemoved => {
                                remove = true;
                                break None;
                            }
                            EvdevIoAction::WouldBlock | EvdevIoAction::Fatal => break None,
                        },
                    }
                }
            };
            if remove {
                devices.remove(idx);
                continue;
            }
            if let Some(key) = key {
                return Some(key);
            }
            idx += 1;
        }
        None
    }
}

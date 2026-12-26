//! H1 acceptance tests for non-blocking multi-device `evdev` discovery,
//! 64-bit `input_event` decoding, `ENODEV` recovery, and expanded TV remote keymap.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use contracts::common::KeyCode;
use hal_input::{
    classify_evdev_io_error, decode_evdev_event, discover_event_paths, map_evdev_keycode,
    parse_evdev_event, EvdevEvent, EvdevInputPort, EvdevIoAction, EvdevKeyState, LinuxEvdevInput,
    EVDEV_EVENT_SIZE,
};

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const EV_MSC: u16 = 4;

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

const KEY_VALUE_RELEASE: i32 = 0;
const KEY_VALUE_PRESS: i32 = 1;
const KEY_VALUE_REPEAT: i32 = 2;

const ENODEV: i32 = 19;

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(0);

fn encode_input_event(
    tv_sec: i64,
    tv_usec: i64,
    event_type: u16,
    code: u16,
    value: i32,
) -> [u8; EVDEV_EVENT_SIZE] {
    let mut buf = [0u8; EVDEV_EVENT_SIZE];
    buf[0..8].copy_from_slice(&tv_sec.to_le_bytes());
    buf[8..16].copy_from_slice(&tv_usec.to_le_bytes());
    buf[16..18].copy_from_slice(&event_type.to_le_bytes());
    buf[18..20].copy_from_slice(&code.to_le_bytes());
    buf[20..24].copy_from_slice(&value.to_le_bytes());
    buf
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "hal_input_h1_{label}_{}_{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct FailingReader {
    raw_os_error: i32,
}

impl Read for FailingReader {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::from_raw_os_error(self.raw_os_error))
    }
}

struct BytesReader {
    data: Vec<u8>,
    pos: usize,
}

impl Read for BytesReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.data.len() {
            return Ok(0);
        }
        let n = (self.data.len() - self.pos).min(buf.len());
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[test]
fn discover_event_paths_finds_only_event_nodes_in_numeric_order() {
    let dir = TempDir::new("discover");
    for name in [
        "event10",
        "event2",
        "event0",
        "mice",
        "mouse0",
        "js0",
        "event",
        "event_foo",
        "notes.txt",
    ] {
        fs::write(dir.path().join(name), []).expect("create test file");
    }
    fs::create_dir_all(dir.path().join("event99")).expect("create fake event dir");

    let paths = discover_event_paths(dir.path()).expect("discover event paths");
    let names: Vec<String> = paths
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["event0", "event2", "event10"]);
}

#[test]
fn open_dir_reads_across_multiple_event_files_and_skips_non_events() {
    let dir = TempDir::new("multi");
    fs::write(
        dir.path().join("event0"),
        encode_input_event(1, 0, EV_KEY, KEY_UP, KEY_VALUE_PRESS),
    )
    .expect("write event0");
    fs::write(
        dir.path().join("event1"),
        encode_input_event(2, 0, EV_KEY, KEY_ENTER, KEY_VALUE_PRESS),
    )
    .expect("write event1");
    fs::write(
        dir.path().join("mice"),
        encode_input_event(3, 0, EV_KEY, KEY_PLAYPAUSE, KEY_VALUE_PRESS),
    )
    .expect("write mice");
    fs::write(
        dir.path().join("event2"),
        encode_input_event(4, 0, EV_KEY, KEY_BACK, KEY_VALUE_PRESS),
    )
    .expect("write event2");

    let input = LinuxEvdevInput::open_dir(dir.path()).expect("open_dir");
    assert_eq!(input.open_device_count(), 3);
    let paths: Vec<String> = input
        .device_paths()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(paths, vec!["event0", "event1", "event2"]);

    assert_eq!(input.next_key(), Some(KeyCode::Up));
    assert_eq!(input.next_key(), Some(KeyCode::Select));
    assert_eq!(input.next_key(), Some(KeyCode::Back));
    assert_eq!(input.next_key(), None);
}

#[test]
fn open_dir_handles_empty_and_missing_directories() {
    let empty = TempDir::new("empty_dir");
    let input = LinuxEvdevInput::open_dir(empty.path()).expect("open empty dir");
    assert_eq!(input.open_device_count(), 0);
    assert_eq!(input.next_key(), None);

    let missing = empty.path().join("does_not_exist");
    assert!(LinuxEvdevInput::open_dir(&missing).is_err());
}

#[cfg(unix)]
#[test]
fn linux_evdev_input_open_fifo_is_nonblocking() {
    let dir = TempDir::new("fifo");
    let fifo = dir.path().join("event0");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "mkfifo should succeed");

    let input = LinuxEvdevInput::open(&fifo).expect("open fifo without blocking");
    assert_eq!(input.next_key(), None);
}

#[test]
fn decode_evdev_event_distinguishes_press_repeat_and_release() {
    let press = encode_input_event(10, 1, EV_KEY, KEY_VOLUMEUP, KEY_VALUE_PRESS);
    let repeat = encode_input_event(10, 2, EV_KEY, KEY_VOLUMEUP, KEY_VALUE_REPEAT);
    let release = encode_input_event(10, 3, EV_KEY, KEY_VOLUMEUP, KEY_VALUE_RELEASE);

    assert_eq!(
        decode_evdev_event(&press),
        Some(EvdevEvent {
            key: KeyCode::VolumeUp,
            state: EvdevKeyState::Press,
        })
    );
    assert_eq!(
        decode_evdev_event(&repeat),
        Some(EvdevEvent {
            key: KeyCode::VolumeUp,
            state: EvdevKeyState::Repeat,
        })
    );
    assert_eq!(
        decode_evdev_event(&release),
        Some(EvdevEvent {
            key: KeyCode::VolumeUp,
            state: EvdevKeyState::Release,
        })
    );

    assert_eq!(parse_evdev_event(&press), Some(KeyCode::VolumeUp));
    assert_eq!(parse_evdev_event(&repeat), None);
    assert_eq!(parse_evdev_event(&release), None);

    for invalid_value in [-1, 3, i32::MAX] {
        let raw = encode_input_event(10, 4, EV_KEY, KEY_ENTER, invalid_value);
        assert_eq!(decode_evdev_event(&raw), None);
    }
    for non_key in [EV_SYN, EV_REL, EV_ABS, EV_MSC] {
        let raw = encode_input_event(10, 5, non_key, KEY_ENTER, KEY_VALUE_PRESS);
        assert_eq!(decode_evdev_event(&raw), None);
    }
}

#[test]
fn decode_evdev_event_handles_64bit_timestamps_and_fields() {
    let raw = encode_input_event(1_760_000_000_i64, 987_654_i64, EV_KEY, KEY_MUTE, KEY_VALUE_PRESS);
    assert_eq!(
        decode_evdev_event(&raw),
        Some(EvdevEvent {
            key: KeyCode::Mute,
            state: EvdevKeyState::Press,
        })
    );
}

#[test]
fn classify_evdev_io_error_maps_enodev_wouldblock_and_interrupted() {
    assert_eq!(
        classify_evdev_io_error(&io::Error::from_raw_os_error(ENODEV)),
        EvdevIoAction::DeviceRemoved
    );
    assert_eq!(
        classify_evdev_io_error(&io::Error::from(io::ErrorKind::WouldBlock)),
        EvdevIoAction::WouldBlock
    );
    assert_eq!(
        classify_evdev_io_error(&io::Error::from(io::ErrorKind::Interrupted)),
        EvdevIoAction::Retry
    );
    assert_eq!(
        classify_evdev_io_error(&io::Error::from(io::ErrorKind::PermissionDenied)),
        EvdevIoAction::Fatal
    );
}

#[test]
fn enodev_recovery_evicts_unplugged_device_and_keeps_other_devices_readable() {
    let payload = encode_input_event(1, 0, EV_KEY, KEY_SELECT, KEY_VALUE_PRESS).to_vec();
    let input = LinuxEvdevInput::open_readers(vec![
        (
            PathBuf::from("/dev/input/event0"),
            Box::new(FailingReader {
                raw_os_error: ENODEV,
            }),
        ),
        (
            PathBuf::from("/dev/input/event1"),
            Box::new(BytesReader {
                data: payload,
                pos: 0,
            }),
        ),
    ]);
    assert_eq!(input.open_device_count(), 2);
    assert_eq!(input.next_key(), Some(KeyCode::Select));
    assert_eq!(input.open_device_count(), 1);
    assert_eq!(
        input.device_paths(),
        vec![PathBuf::from("/dev/input/event1")]
    );
    assert_eq!(input.next_key(), None);
}

#[test]
fn map_evdev_keycode_covers_tv_remote_keymap_and_aliases() {
    let cases = [
        (KEY_BACK, KeyCode::Back),
        (KEY_ESC, KeyCode::Back),
        (KEY_EXIT, KeyCode::Back),
        (KEY_UP, KeyCode::Up),
        (KEY_DOWN, KeyCode::Down),
        (KEY_LEFT, KeyCode::Left),
        (KEY_RIGHT, KeyCode::Right),
        (KEY_ENTER, KeyCode::Select),
        (KEY_KPENTER, KeyCode::Select),
        (KEY_OK, KeyCode::Select),
        (KEY_SELECT, KeyCode::Select),
        (KEY_PLAYPAUSE, KeyCode::PlayPause),
        (KEY_SPACE, KeyCode::PlayPause),
        (KEY_PLAY, KeyCode::PlayPause),
        (KEY_PAUSE, KeyCode::PlayPause),
        (KEY_VOLUMEUP, KeyCode::VolumeUp),
        (KEY_VOLUMEDOWN, KeyCode::VolumeDown),
        (KEY_MUTE, KeyCode::Mute),
        (KEY_HOME, KeyCode::Home),
        (KEY_HOMEPAGE, KeyCode::Home),
        (KEY_MENU, KeyCode::Home),
    ];

    for (code, expected) in cases {
        assert_eq!(
            map_evdev_keycode(code),
            Some(expected),
            "evdev code {code} should map to {expected:?}"
        );
    }
}

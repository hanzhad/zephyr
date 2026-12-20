use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::path::Path;
use std::sync::Mutex;

use tvos_protocol::{NavigationKey, TouchDeltaFrame, TvOsHostEvent};

use crate::network::WifiBand;

pub const SCREEN_W: i32 = 1920;
pub const SCREEN_H: i32 = 1080;

pub const SCROLL_KEY_THRESHOLD: i32 = 24;

pub const POINTER_NAME: &str = "tvos-pointer";
pub const KBD_NAME: &str = "tvos-kbd";

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const EV_ABS: u16 = 0x03;

pub const SYN_REPORT: u16 = 0x00;

pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_WHEEL: u16 = 0x08;

pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;

pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;

pub const KEY_ESC: u16 = 1;
pub const KEY_1: u16 = 2;
pub const KEY_2: u16 = 3;
pub const KEY_3: u16 = 4;
pub const KEY_4: u16 = 5;
pub const KEY_5: u16 = 6;
pub const KEY_6: u16 = 7;
pub const KEY_7: u16 = 8;
pub const KEY_8: u16 = 9;
pub const KEY_9: u16 = 10;
pub const KEY_0: u16 = 11;
pub const KEY_ENTER: u16 = 28;
pub const KEY_HOME: u16 = 102;
pub const KEY_UP: u16 = 103;
pub const KEY_LEFT: u16 = 105;
pub const KEY_RIGHT: u16 = 106;
pub const KEY_DOWN: u16 = 108;
pub const KEY_MUTE: u16 = 113;
pub const KEY_VOLUMEDOWN: u16 = 114;
pub const KEY_VOLUMEUP: u16 = 115;
pub const KEY_PAUSE: u16 = 119;
pub const KEY_STOP: u16 = 128;
pub const KEY_MENU: u16 = 139;
pub const KEY_BACK: u16 = 158;
pub const KEY_NEXTSONG: u16 = 163;
pub const KEY_PLAYPAUSE: u16 = 164;
pub const KEY_PREVIOUSSONG: u16 = 165;
pub const KEY_REWIND: u16 = 168;
pub const KEY_HOMEPAGE: u16 = 172;
pub const KEY_PLAY: u16 = 207;
pub const KEY_FASTFORWARD: u16 = 208;
pub const KEY_OK: u16 = 352;
pub const KEY_INFO: u16 = 358;
pub const KEY_CHANNELUP: u16 = 402;
pub const KEY_CHANNELDOWN: u16 = 403;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputEvent {
    pub tv_sec: i64,
    pub tv_usec: i64,
    pub type_: u16,
    pub code: u16,
    pub value: i32,
}

impl InputEvent {
    pub const fn new(type_: u16, code: u16, value: i32) -> Self {
        Self {
            tv_sec: 0,
            tv_usec: 0,
            type_,
            code,
            value,
        }
    }

    pub fn to_le_bytes(self) -> [u8; 24] {
        let mut out = [0u8; 24];
        out[0..8].copy_from_slice(&self.tv_sec.to_le_bytes());
        out[8..16].copy_from_slice(&self.tv_usec.to_le_bytes());
        out[16..18].copy_from_slice(&self.type_.to_le_bytes());
        out[18..20].copy_from_slice(&self.code.to_le_bytes());
        out[20..24].copy_from_slice(&self.value.to_le_bytes());
        out
    }

    pub fn to_le_bytes_32(self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[0..4].copy_from_slice(&(self.tv_sec as i32).to_le_bytes());
        out[4..8].copy_from_slice(&(self.tv_usec as i32).to_le_bytes());
        out[8..10].copy_from_slice(&self.type_.to_le_bytes());
        out[10..12].copy_from_slice(&self.code.to_le_bytes());
        out[12..16].copy_from_slice(&self.value.to_le_bytes());
        out
    }

    pub fn from_le_bytes_64(bytes: &[u8]) -> Option<Self> {
        let b: &[u8; 24] = bytes.get(..24)?.try_into().ok()?;
        Some(Self {
            tv_sec: i64::from_le_bytes(b[0..8].try_into().ok()?),
            tv_usec: i64::from_le_bytes(b[8..16].try_into().ok()?),
            type_: u16::from_le_bytes(b[16..18].try_into().ok()?),
            code: u16::from_le_bytes(b[18..20].try_into().ok()?),
            value: i32::from_le_bytes(b[20..24].try_into().ok()?),
        })
    }

    pub fn from_le_bytes_32(bytes: &[u8]) -> Option<Self> {
        let b: &[u8; 16] = bytes.get(..16)?.try_into().ok()?;
        Some(Self {
            tv_sec: i64::from(i32::from_le_bytes(b[0..4].try_into().ok()?)),
            tv_usec: i64::from(i32::from_le_bytes(b[4..8].try_into().ok()?)),
            type_: u16::from_le_bytes(b[8..10].try_into().ok()?),
            code: u16::from_le_bytes(b[10..12].try_into().ok()?),
            value: i32::from_le_bytes(b[12..16].try_into().ok()?),
        })
    }

    pub fn from_le_bytes_with_layout(bytes: &[u8], layout: EvdevEventLayout) -> Option<Self> {
        match layout {
            EvdevEventLayout::Bit64 => Self::from_le_bytes_64(bytes),
            EvdevEventLayout::Bit32 => Self::from_le_bytes_32(bytes),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvdevEventLayout {
    Bit64,
    Bit32,
}

impl EvdevEventLayout {
    pub const fn byte_len(self) -> usize {
        match self {
            Self::Bit64 => 24,
            Self::Bit32 => 16,
        }
    }

    pub const fn native() -> Self {
        if std::mem::size_of::<usize>() == 8 {
            Self::Bit64
        } else {
            Self::Bit32
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InboundKeySource {
    Evdev,
    HdmiCec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InboundKeyAction {
    Press,
    Repeat,
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InboundKey {
    Navigation(NavigationKey),
    Play,
    Pause,
    Stop,
    Rewind,
    FastForward,
    VolumeUp,
    VolumeDown,
    ChannelUp,
    ChannelDown,
    Digit(u8),
}

impl InboundKey {
    pub const fn to_navigation_key(self) -> Option<NavigationKey> {
        match self {
            Self::Navigation(key) => Some(key),
            Self::Play | Self::Pause => Some(NavigationKey::PlayPause),
            Self::Rewind => Some(NavigationKey::Prev),
            Self::FastForward => Some(NavigationKey::Next),
            Self::Stop
            | Self::VolumeUp
            | Self::VolumeDown
            | Self::ChannelUp
            | Self::ChannelDown
            | Self::Digit(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InboundKeyEvent {
    pub source: InboundKeySource,
    pub key: InboundKey,
    pub action: InboundKeyAction,
    pub raw_code: u16,
}

impl InboundKeyEvent {
    pub fn to_host_event(self) -> Option<TvOsHostEvent> {
        if self.action == InboundKeyAction::Release {
            return None;
        }
        self.key
            .to_navigation_key()
            .map(|k| TvOsHostEvent::key_input(k, self.action == InboundKeyAction::Repeat))
    }
}

pub fn linux_keycode_to_inbound_key(code: u16) -> Option<InboundKey> {
    match code {
        KEY_UP => Some(InboundKey::Navigation(NavigationKey::Up)),
        KEY_DOWN => Some(InboundKey::Navigation(NavigationKey::Down)),
        KEY_LEFT => Some(InboundKey::Navigation(NavigationKey::Left)),
        KEY_RIGHT => Some(InboundKey::Navigation(NavigationKey::Right)),
        KEY_ENTER | KEY_OK => Some(InboundKey::Navigation(NavigationKey::Ok)),
        KEY_BACK | KEY_ESC => Some(InboundKey::Navigation(NavigationKey::Back)),
        KEY_HOME | KEY_HOMEPAGE => Some(InboundKey::Navigation(NavigationKey::Home)),
        KEY_PLAYPAUSE => Some(InboundKey::Navigation(NavigationKey::PlayPause)),
        KEY_PLAY => Some(InboundKey::Play),
        KEY_PAUSE => Some(InboundKey::Pause),
        KEY_STOP => Some(InboundKey::Stop),
        KEY_REWIND => Some(InboundKey::Rewind),
        KEY_FASTFORWARD => Some(InboundKey::FastForward),
        KEY_VOLUMEUP => Some(InboundKey::VolumeUp),
        KEY_VOLUMEDOWN => Some(InboundKey::VolumeDown),
        KEY_MUTE => Some(InboundKey::Navigation(NavigationKey::Mute)),
        KEY_CHANNELUP => Some(InboundKey::ChannelUp),
        KEY_CHANNELDOWN => Some(InboundKey::ChannelDown),
        KEY_MENU => Some(InboundKey::Navigation(NavigationKey::Menu)),
        KEY_INFO => Some(InboundKey::Navigation(NavigationKey::Info)),
        KEY_PREVIOUSSONG => Some(InboundKey::Navigation(NavigationKey::Prev)),
        KEY_NEXTSONG => Some(InboundKey::Navigation(NavigationKey::Next)),
        KEY_0 => Some(InboundKey::Digit(0)),
        KEY_1 => Some(InboundKey::Digit(1)),
        KEY_2 => Some(InboundKey::Digit(2)),
        KEY_3 => Some(InboundKey::Digit(3)),
        KEY_4 => Some(InboundKey::Digit(4)),
        KEY_5 => Some(InboundKey::Digit(5)),
        KEY_6 => Some(InboundKey::Digit(6)),
        KEY_7 => Some(InboundKey::Digit(7)),
        KEY_8 => Some(InboundKey::Digit(8)),
        KEY_9 => Some(InboundKey::Digit(9)),
        _ => None,
    }
}

pub fn parse_evdev_key_event(event: InputEvent) -> Option<InboundKeyEvent> {
    if event.type_ != EV_KEY {
        return None;
    }
    let action = match event.value {
        0 => InboundKeyAction::Release,
        1 => InboundKeyAction::Press,
        2 => InboundKeyAction::Repeat,
        _ => return None,
    };
    let key = linux_keycode_to_inbound_key(event.code)?;
    Some(InboundKeyEvent {
        source: InboundKeySource::Evdev,
        key,
        action,
        raw_code: event.code,
    })
}

/// Streaming reader decoding Linux `evdev` `input_event` records into `InboundKeyEvent`s.
#[derive(Debug)]
pub struct EvdevKeyReader<R> {
    reader: R,
    layout: EvdevEventLayout,
}

impl EvdevKeyReader<File> {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = File::open(path)?;
        Ok(Self::with_native_layout(file))
    }
}

impl<R: Read> EvdevKeyReader<R> {
    pub fn new(reader: R, layout: EvdevEventLayout) -> Self {
        Self { reader, layout }
    }

    pub fn with_native_layout(reader: R) -> Self {
        Self::new(reader, EvdevEventLayout::native())
    }

    pub fn read_raw_event(&mut self) -> io::Result<Option<InputEvent>> {
        let need = self.layout.byte_len();
        let mut buf = [0u8; 24];
        let mut read = 0;
        while read < need {
            match self.reader.read(&mut buf[read..need]) {
                Ok(0) if read == 0 => return Ok(None),
                Ok(0) => {
                    return Err(io::Error::new(
                        ErrorKind::UnexpectedEof,
                        "truncated evdev input_event record",
                    ));
                }
                Ok(n) => read += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        InputEvent::from_le_bytes_with_layout(&buf[..need], self.layout).ok_or_else(|| {
            io::Error::new(ErrorKind::InvalidData, "invalid evdev input_event bytes")
        })
        .map(Some)
    }

    pub fn next_key_event(&mut self) -> io::Result<Option<InboundKeyEvent>> {
        while let Some(raw) = self.read_raw_event()? {
            if let Some(ev) = parse_evdev_key_event(raw) {
                return Ok(Some(ev));
            }
        }
        Ok(None)
    }

    pub fn drain_key_events(&mut self) -> io::Result<Vec<InboundKeyEvent>> {
        let mut out = Vec::new();
        while let Some(ev) = self.next_key_event()? {
            out.push(ev);
        }
        Ok(out)
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputId {
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UinputSetup {
    pub id: InputId,
    pub name: [u8; 80],
    pub ff_effects_max: u32,
}

impl UinputSetup {
    pub fn new(name: &str, bustype: u16, vendor: u16, product: u16, version: u16) -> Self {
        let mut name_buf = [0u8; 80];
        let bytes = name.as_bytes();
        let copy_len = bytes.len().min(79);
        name_buf[..copy_len].copy_from_slice(&bytes[..copy_len]);
        Self {
            id: InputId {
                bustype,
                vendor,
                product,
                version,
            },
            name: name_buf,
            ff_effects_max: 0,
        }
    }

    pub fn to_le_bytes(self) -> [u8; 92] {
        let mut out = [0u8; 92];
        out[0..2].copy_from_slice(&self.id.bustype.to_le_bytes());
        out[2..4].copy_from_slice(&self.id.vendor.to_le_bytes());
        out[4..6].copy_from_slice(&self.id.product.to_le_bytes());
        out[6..8].copy_from_slice(&self.id.version.to_le_bytes());
        out[8..88].copy_from_slice(&self.name);
        out[88..92].copy_from_slice(&self.ff_effects_max.to_le_bytes());
        out
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputAbsInfo {
    pub value: i32,
    pub minimum: i32,
    pub maximum: i32,
    pub fuzz: i32,
    pub flat: i32,
    pub resolution: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UinputAbsSetup {
    pub code: u16,
    pub pad: u16,
    pub absinfo: InputAbsInfo,
}

impl UinputAbsSetup {
    pub const fn new(code: u16, minimum: i32, maximum: i32) -> Self {
        Self {
            code,
            pad: 0,
            absinfo: InputAbsInfo {
                value: 0,
                minimum,
                maximum,
                fuzz: 0,
                flat: 0,
                resolution: 0,
            },
        }
    }

    pub fn to_le_bytes(self) -> [u8; 28] {
        let mut out = [0u8; 28];
        out[0..2].copy_from_slice(&self.code.to_le_bytes());
        out[2..4].copy_from_slice(&self.pad.to_le_bytes());
        out[4..8].copy_from_slice(&self.absinfo.value.to_le_bytes());
        out[8..12].copy_from_slice(&self.absinfo.minimum.to_le_bytes());
        out[12..16].copy_from_slice(&self.absinfo.maximum.to_le_bytes());
        out[16..20].copy_from_slice(&self.absinfo.fuzz.to_le_bytes());
        out[20..24].copy_from_slice(&self.absinfo.flat.to_le_bytes());
        out[24..28].copy_from_slice(&self.absinfo.resolution.to_le_bytes());
        out
    }
}

pub fn clamp_abs(fx: f32, fy: f32, width: i32, height: i32) -> (i32, i32) {
    let cx = fx.clamp(0.0, 1.0);
    let cy = fy.clamp(0.0, 1.0);
    let ax = (cx * (width - 1) as f32).round() as i32;
    let ay = (cy * (height - 1) as f32).round() as i32;
    (ax, ay)
}

pub fn build_pointer_move_events(fx: f32, fy: f32) -> Vec<InputEvent> {
    let (ax, ay) = clamp_abs(fx, fy, SCREEN_W, SCREEN_H);
    vec![
        InputEvent::new(EV_ABS, ABS_X, ax),
        InputEvent::new(EV_ABS, ABS_Y, ay),
        InputEvent::new(EV_SYN, SYN_REPORT, 0),
    ]
}

pub fn navigation_key_to_linux_keycode(key: NavigationKey) -> u16 {
    match key {
        NavigationKey::Up => KEY_UP,
        NavigationKey::Down => KEY_DOWN,
        NavigationKey::Left => KEY_LEFT,
        NavigationKey::Right => KEY_RIGHT,
        NavigationKey::Ok => KEY_ENTER,
        NavigationKey::Back => KEY_BACK,
        NavigationKey::Home => KEY_HOMEPAGE,
        NavigationKey::PlayPause => KEY_PLAYPAUSE,
        NavigationKey::Mute => KEY_MUTE,
        NavigationKey::Menu => KEY_MENU,
        NavigationKey::Info => KEY_INFO,
        NavigationKey::Prev => KEY_PREVIOUSSONG,
        NavigationKey::Next => KEY_NEXTSONG,
    }
}

pub fn build_key_events(keycode: u16, press: bool, release: bool) -> Vec<InputEvent> {
    let mut out = Vec::new();
    if press {
        out.push(InputEvent::new(EV_KEY, keycode, 1));
        out.push(InputEvent::new(EV_SYN, SYN_REPORT, 0));
    }
    if release {
        out.push(InputEvent::new(EV_KEY, keycode, 0));
        out.push(InputEvent::new(EV_SYN, SYN_REPORT, 0));
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamepadEvent {
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    South,
    East,
    North,
    West,
    Guide,
    Start,
    Select,
    L1,
    R1,
    L2(u8),
    R2(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekDirection {
    Backward,
    Forward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekSpeedTier {
    X1 = 1,
    X2 = 2,
    X4 = 4,
    X8 = 8,
}

impl SeekSpeedTier {
    pub const fn multiplier(self) -> u8 {
        self as u8
    }
}

/// Maps an `0..=255` analog `L2`/`R2` trigger value into the `1x`/`2x`/`4x`/`8x` seek curve
/// (with `< 16` deadzone returning `None`).
pub fn map_trigger_seek_speed(raw: u8) -> Option<SeekSpeedTier> {
    match raw {
        0..=15 => None,
        16..=79 => Some(SeekSpeedTier::X1),
        80..=143 => Some(SeekSpeedTier::X2),
        144..=207 => Some(SeekSpeedTier::X4),
        208..=255 => Some(SeekSpeedTier::X8),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamepadInputAction {
    Key(NavigationKey),
    Seek {
        direction: SeekDirection,
        speed: Option<SeekSpeedTier>,
    },
}

pub fn map_gamepad_event(event: GamepadEvent) -> GamepadInputAction {
    match event {
        GamepadEvent::DpadUp => GamepadInputAction::Key(NavigationKey::Up),
        GamepadEvent::DpadDown => GamepadInputAction::Key(NavigationKey::Down),
        GamepadEvent::DpadLeft => GamepadInputAction::Key(NavigationKey::Left),
        GamepadEvent::DpadRight => GamepadInputAction::Key(NavigationKey::Right),
        GamepadEvent::South => GamepadInputAction::Key(NavigationKey::Ok),
        GamepadEvent::East => GamepadInputAction::Key(NavigationKey::Back),
        GamepadEvent::Guide => GamepadInputAction::Key(NavigationKey::Home),
        GamepadEvent::Start => GamepadInputAction::Key(NavigationKey::Menu),
        GamepadEvent::Select => GamepadInputAction::Key(NavigationKey::Info),
        GamepadEvent::North => GamepadInputAction::Key(NavigationKey::PlayPause),
        GamepadEvent::West => GamepadInputAction::Key(NavigationKey::Mute),
        GamepadEvent::L1 => GamepadInputAction::Key(NavigationKey::Prev),
        GamepadEvent::R1 => GamepadInputAction::Key(NavigationKey::Next),
        GamepadEvent::L2(val) => GamepadInputAction::Seek {
            direction: SeekDirection::Backward,
            speed: map_trigger_seek_speed(val),
        },
        GamepadEvent::R2(val) => GamepadInputAction::Seek {
            direction: SeekDirection::Forward,
            speed: map_trigger_seek_speed(val),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VirtualPointerState {
    pub x: f32,
    pub y: f32,
    pub visible: bool,
    pub pressed: bool,
}

impl Default for VirtualPointerState {
    fn default() -> Self {
        Self {
            x: (SCREEN_W as f32) / 2.0,
            y: (SCREEN_H as f32) / 2.0,
            visible: false,
            pressed: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TouchDeltaOutcome {
    pub keys: Vec<NavigationKey>,
    pub pointer: VirtualPointerState,
}

/// Processes `0x01` `TOUCH_DELTA` frames into virtual pointer movement and discrete LRUD scroll keys
/// using `SCROLL_KEY_THRESHOLD = 24`.
#[derive(Debug, Default)]
pub struct TouchDeltaAccumulator {
    pointer: VirtualPointerState,
    scroll_acc_x: i32,
    scroll_acc_y: i32,
}

impl TouchDeltaAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pointer(&self) -> VirtualPointerState {
        self.pointer
    }

    pub fn process(&mut self, frame: TouchDeltaFrame) -> TouchDeltaOutcome {
        let mut keys = Vec::new();

        if frame.tap {
            self.pointer.visible = true;
            self.pointer.pressed = !frame.phase_end;
            keys.push(NavigationKey::Ok);
        } else if frame.right_click {
            self.pointer.pressed = false;
            keys.push(NavigationKey::Back);
        } else if frame.scroll {
            self.scroll_acc_x += frame.dx as i32;
            self.scroll_acc_y += frame.dy as i32;

            while self.scroll_acc_y <= -SCROLL_KEY_THRESHOLD {
                keys.push(NavigationKey::Up);
                self.scroll_acc_y += SCROLL_KEY_THRESHOLD;
            }
            while self.scroll_acc_y >= SCROLL_KEY_THRESHOLD {
                keys.push(NavigationKey::Down);
                self.scroll_acc_y -= SCROLL_KEY_THRESHOLD;
            }
            while self.scroll_acc_x <= -SCROLL_KEY_THRESHOLD {
                keys.push(NavigationKey::Left);
                self.scroll_acc_x += SCROLL_KEY_THRESHOLD;
            }
            while self.scroll_acc_x >= SCROLL_KEY_THRESHOLD {
                keys.push(NavigationKey::Right);
                self.scroll_acc_x -= SCROLL_KEY_THRESHOLD;
            }

            if frame.phase_end {
                self.scroll_acc_x = 0;
                self.scroll_acc_y = 0;
            }
        } else {
            self.pointer.x = (self.pointer.x + frame.dx as f32).clamp(0.0, SCREEN_W as f32);
            self.pointer.y = (self.pointer.y + frame.dy as f32).clamp(0.0, SCREEN_H as f32);
            self.pointer.visible = true;
            self.pointer.pressed = !frame.phase_end;
        }

        TouchDeltaOutcome {
            keys,
            pointer: self.pointer,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BluezDeviceKind {
    Audio,
    Gamepad,
    Remote,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BluezPairingState {
    Unpaired,
    Pairing,
    Paired,
    Connected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluezDevice {
    pub address: String,
    pub name: String,
    pub kind: BluezDeviceKind,
    pub state: BluezPairingState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoexistenceWarning {
    pub reason: String,
    pub recommended_wifi_band: WifiBand,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BluezError {
    #[error("invalid Bluetooth MAC address: {0}")]
    InvalidAddress(String),
    #[error("unknown Bluetooth device: {0}")]
    UnknownDevice(String),
}

/// Evaluates whether Bluetooth audio/gamepad activity contends with 2.4 GHz Wi-Fi.
/// Returns `None` on 5 GHz Wi-Fi or wired Ethernet (`WifiBand::None`).
pub fn warn_24ghz_coexistence(
    bt_audio_active: bool,
    bt_gamepad_active: bool,
    wifi_band: WifiBand,
) -> Option<CoexistenceWarning> {
    if wifi_band == WifiBand::Band24Ghz && (bt_audio_active || bt_gamepad_active) {
        let mut active = Vec::new();
        if bt_audio_active {
            active.push("Bluetooth audio");
        }
        if bt_gamepad_active {
            active.push("Bluetooth gamepad");
        }
        Some(CoexistenceWarning {
            reason: format!(
                "{} active on 2.4 GHz Wi-Fi; switch Wi-Fi to 5 GHz to avoid packet jitter",
                active.join(" and ")
            ),
            recommended_wifi_band: WifiBand::Band5Ghz,
        })
    } else {
        None
    }
}

pub fn is_valid_bt_mac(addr: &str) -> bool {
    let parts: Vec<&str> = addr.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// BlueZ pairing state tracker and 2.4 GHz Wi-Fi coexistence policy.
#[derive(Debug, Default)]
pub struct BluezPairingPolicy {
    devices: Vec<BluezDevice>,
}

impl BluezPairingPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pair_device(
        &mut self,
        address: &str,
        name: &str,
        kind: BluezDeviceKind,
    ) -> Result<(), BluezError> {
        if !is_valid_bt_mac(address) {
            return Err(BluezError::InvalidAddress(address.to_owned()));
        }
        if let Some(existing) = self.devices.iter_mut().find(|d| d.address.eq_ignore_ascii_case(address)) {
            existing.name = name.to_owned();
            existing.kind = kind;
            existing.state = BluezPairingState::Paired;
        } else {
            self.devices.push(BluezDevice {
                address: address.to_ascii_uppercase(),
                name: name.to_owned(),
                kind,
                state: BluezPairingState::Paired,
            });
        }
        Ok(())
    }

    pub fn set_connected(&mut self, address: &str, connected: bool) -> Result<(), BluezError> {
        let dev = self
            .devices
            .iter_mut()
            .find(|d| d.address.eq_ignore_ascii_case(address))
            .ok_or_else(|| BluezError::UnknownDevice(address.to_owned()))?;
        dev.state = if connected {
            BluezPairingState::Connected
        } else {
            BluezPairingState::Paired
        };
        Ok(())
    }

    pub fn coexistence_warning(&self, wifi_band: WifiBand) -> Option<CoexistenceWarning> {
        let bt_audio = self.devices.iter().any(|d| {
            d.kind == BluezDeviceKind::Audio && d.state == BluezPairingState::Connected
        });
        let bt_gamepad = self.devices.iter().any(|d| {
            d.kind == BluezDeviceKind::Gamepad && d.state == BluezPairingState::Connected
        });
        warn_24ghz_coexistence(bt_audio, bt_gamepad, wifi_band)
    }

    pub fn devices(&self) -> &[BluezDevice] {
        &self.devices
    }
}

/// Unified system input arbiter coordinating `uinput` virtual device events, gamepad ->
/// `NavigationKey`/`L2`/`R2` seek mapping, `0x01` `TOUCH_DELTA` pointer/scroll accumulation,
/// and BlueZ pairing/coexistence policy.
#[derive(Debug, Default)]
pub struct InputArbiter {
    touch: Mutex<TouchDeltaAccumulator>,
    bluez: Mutex<BluezPairingPolicy>,
}

impl InputArbiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn process_touch_delta(&self, frame: TouchDeltaFrame) -> TouchDeltaOutcome {
        self.touch
            .lock()
            .map(|mut t| t.process(frame))
            .unwrap_or_else(|_| TouchDeltaOutcome {
                keys: Vec::new(),
                pointer: VirtualPointerState::default(),
            })
    }

    pub fn virtual_pointer(&self) -> VirtualPointerState {
        self.touch
            .lock()
            .map(|t| t.pointer())
            .unwrap_or_default()
    }

    pub fn map_gamepad(&self, event: GamepadEvent) -> GamepadInputAction {
        map_gamepad_event(event)
    }

    pub fn pair_bluetooth(
        &self,
        address: &str,
        name: &str,
        kind: BluezDeviceKind,
    ) -> Result<(), BluezError> {
        self.bluez
            .lock()
            .map_err(|_| BluezError::UnknownDevice("lock poisoned".into()))?
            .pair_device(address, name, kind)
    }

    pub fn set_bluetooth_connected(
        &self,
        address: &str,
        connected: bool,
    ) -> Result<(), BluezError> {
        self.bluez
            .lock()
            .map_err(|_| BluezError::UnknownDevice("lock poisoned".into()))?
            .set_connected(address, connected)
    }

    pub fn check_wifi_coexistence(&self, wifi_band: WifiBand) -> Option<CoexistenceWarning> {
        self.bluez
            .lock()
            .ok()
            .and_then(|b| b.coexistence_warning(wifi_band))
    }
}

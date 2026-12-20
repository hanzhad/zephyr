use std::io::{self, BufRead};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use tvos_protocol::{CecPowerState, NavigationKey};

use crate::input::{InboundKey, InboundKeyAction, InboundKeyEvent, InboundKeySource};

pub const CEC_OP_USER_CONTROL_PRESSED: u8 = 0x44;
pub const CEC_OP_USER_CONTROL_RELEASED: u8 = 0x45;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CecError {
    #[error("HDMI-CEC unavailable: {0}")]
    Unavailable(String),
}

pub fn build_cec_standby_cmd(device: &str) -> Vec<String> {
    vec![
        "cec-ctl".to_owned(),
        "-d".to_owned(),
        device.to_owned(),
        "--to".to_owned(),
        "0".to_owned(),
        "--standby".to_owned(),
    ]
}

pub fn build_cec_wake_cmd(device: &str) -> Vec<String> {
    vec![
        "cec-ctl".to_owned(),
        "-d".to_owned(),
        device.to_owned(),
        "--to".to_owned(),
        "0".to_owned(),
        "--image-view-on".to_owned(),
    ]
}

pub fn build_cec_active_source_cmd(device: &str) -> Vec<String> {
    vec![
        "cec-ctl".to_owned(),
        "-d".to_owned(),
        device.to_owned(),
        "--active-source".to_owned(),
        "phys-addr=1.0.0.0".to_owned(),
    ]
}

pub trait CecController: Send + Sync {
    fn power_state(&self) -> CecPowerState;
    fn standby(&self) -> Result<CecPowerState, CecError>;
    fn wake(&self) -> Result<CecPowerState, CecError>;
    fn set_active_source(&self) -> Result<(), CecError>;
}

/// Real `/dev/cec0` + `cec-ctl` controller.
#[derive(Debug)]
pub struct LinuxCecController {
    device_path: String,
    state: Mutex<CecPowerState>,
}

impl LinuxCecController {
    pub fn new(device_path: impl Into<String>) -> Self {
        Self {
            device_path: device_path.into(),
            state: Mutex::new(CecPowerState::Unknown),
        }
    }

    pub fn device_path(&self) -> &str {
        &self.device_path
    }

    fn run_cec_cmd(&self, cmd: &[String]) -> Result<(), CecError> {
        if !Path::new(&self.device_path).exists() {
            return Err(CecError::Unavailable(format!(
                "{} does not exist",
                self.device_path
            )));
        }
        let (prog, args) = cmd
            .split_first()
            .ok_or_else(|| CecError::Unavailable("empty command".into()))?;
        let out = Command::new(prog)
            .args(args)
            .output()
            .map_err(|e| CecError::Unavailable(e.to_string()))?;
        if !out.status.success() {
            return Err(CecError::Unavailable(
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ));
        }
        Ok(())
    }
}

impl Default for LinuxCecController {
    fn default() -> Self {
        Self::new("/dev/cec0")
    }
}

impl CecController for LinuxCecController {
    fn power_state(&self) -> CecPowerState {
        self.state.lock().map(|g| *g).unwrap_or(CecPowerState::Unknown)
    }

    fn standby(&self) -> Result<CecPowerState, CecError> {
        self.run_cec_cmd(&build_cec_standby_cmd(&self.device_path))?;
        if let Ok(mut g) = self.state.lock() {
            *g = CecPowerState::Standby;
        }
        Ok(CecPowerState::Standby)
    }

    fn wake(&self) -> Result<CecPowerState, CecError> {
        self.run_cec_cmd(&build_cec_wake_cmd(&self.device_path))?;
        if let Ok(mut g) = self.state.lock() {
            *g = CecPowerState::On;
        }
        Ok(CecPowerState::On)
    }

    fn set_active_source(&self) -> Result<(), CecError> {
        self.run_cec_cmd(&build_cec_active_source_cmd(&self.device_path))
    }
}

/// Deterministic headless CEC mock for WSL2 tests.
#[derive(Debug)]
pub struct MockCecController {
    inner: Mutex<MockCecState>,
}

#[derive(Debug)]
struct MockCecState {
    power: CecPowerState,
    available: bool,
    history: Vec<&'static str>,
}

impl MockCecController {
    pub fn new(initial: CecPowerState) -> Self {
        Self {
            inner: Mutex::new(MockCecState {
                power: initial,
                available: true,
                history: Vec::new(),
            }),
        }
    }

    pub fn set_available(&self, available: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.available = available;
        }
    }

    pub fn history(&self) -> Vec<&'static str> {
        self.inner
            .lock()
            .map(|g| g.history.clone())
            .unwrap_or_default()
    }
}

impl Default for MockCecController {
    fn default() -> Self {
        Self::new(CecPowerState::On)
    }
}

impl CecController for MockCecController {
    fn power_state(&self) -> CecPowerState {
        self.inner
            .lock()
            .map(|g| g.power)
            .unwrap_or(CecPowerState::Unknown)
    }

    fn standby(&self) -> Result<CecPowerState, CecError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| CecError::Unavailable("mock lock poisoned".into()))?;
        if !g.available {
            return Err(CecError::Unavailable("mock CEC disabled".into()));
        }
        g.power = CecPowerState::Standby;
        g.history.push("standby");
        Ok(CecPowerState::Standby)
    }

    fn wake(&self) -> Result<CecPowerState, CecError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| CecError::Unavailable("mock lock poisoned".into()))?;
        if !g.available {
            return Err(CecError::Unavailable("mock CEC disabled".into()));
        }
        g.power = CecPowerState::On;
        g.history.push("wake");
        Ok(CecPowerState::On)
    }

    fn set_active_source(&self) -> Result<(), CecError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| CecError::Unavailable("mock lock poisoned".into()))?;
        if !g.available {
            return Err(CecError::Unavailable("mock CEC disabled".into()));
        }
        g.history.push("active_source");
        Ok(())
    }
}

pub fn cec_ui_code_to_inbound_key(ui_code: u8) -> Option<InboundKey> {
    match ui_code {
        0x00 => Some(InboundKey::Navigation(NavigationKey::Ok)),
        0x01 => Some(InboundKey::Navigation(NavigationKey::Up)),
        0x02 => Some(InboundKey::Navigation(NavigationKey::Down)),
        0x03 => Some(InboundKey::Navigation(NavigationKey::Left)),
        0x04 => Some(InboundKey::Navigation(NavigationKey::Right)),
        0x09 => Some(InboundKey::Navigation(NavigationKey::Home)),
        0x0A | 0x0B => Some(InboundKey::Navigation(NavigationKey::Menu)),
        0x0D => Some(InboundKey::Navigation(NavigationKey::Back)),
        0x20..=0x29 => Some(InboundKey::Digit(ui_code - 0x20)),
        0x30 => Some(InboundKey::ChannelUp),
        0x31 => Some(InboundKey::ChannelDown),
        0x35 => Some(InboundKey::Navigation(NavigationKey::Info)),
        0x41 => Some(InboundKey::VolumeUp),
        0x42 => Some(InboundKey::VolumeDown),
        0x43 => Some(InboundKey::Navigation(NavigationKey::Mute)),
        0x44 | 0x60 => Some(InboundKey::Play),
        0x45 => Some(InboundKey::Stop),
        0x46 => Some(InboundKey::Pause),
        0x48 => Some(InboundKey::Rewind),
        0x49 => Some(InboundKey::FastForward),
        0x4B => Some(InboundKey::Navigation(NavigationKey::Next)),
        0x4C => Some(InboundKey::Navigation(NavigationKey::Prev)),
        0x61 => Some(InboundKey::Navigation(NavigationKey::PlayPause)),
        _ => None,
    }
}

pub fn parse_cec_frame(
    frame: &[u8],
    last_pressed: Option<(InboundKey, u8)>,
) -> Option<InboundKeyEvent> {
    if frame.len() >= 3 && frame[1] == CEC_OP_USER_CONTROL_PRESSED {
        let ui_code = frame[2];
        let key = cec_ui_code_to_inbound_key(ui_code)?;
        return Some(InboundKeyEvent {
            source: InboundKeySource::HdmiCec,
            key,
            action: InboundKeyAction::Press,
            raw_code: u16::from(ui_code),
        });
    }
    if frame.len() >= 2 && frame[1] == CEC_OP_USER_CONTROL_RELEASED {
        let (key, ui_code) = last_pressed?;
        return Some(InboundKeyEvent {
            source: InboundKeySource::HdmiCec,
            key,
            action: InboundKeyAction::Release,
            raw_code: u16::from(ui_code),
        });
    }
    None
}

fn parse_colon_hex_token(token: &str) -> Option<Vec<u8>> {
    let trimmed = token.trim_matches(|c: char| !c.is_ascii_hexdigit() && c != ':');
    if !trimmed.contains(':') {
        return None;
    }
    let mut bytes = Vec::new();
    for part in trimmed.split(':') {
        if part.len() != 2 {
            return None;
        }
        bytes.push(u8::from_str_radix(part, 16).ok()?);
    }
    (bytes.len() >= 2).then_some(bytes)
}

fn parse_colon_hex_frame(line: &str) -> Option<Vec<u8>> {
    let trimmed = line.trim();
    if !trimmed.is_empty() && !trimmed.contains(char::is_whitespace) {
        return parse_colon_hex_token(trimmed);
    }

    let frame_slice = trimmed
        .rsplit_once(">>")
        .or_else(|| trimmed.rsplit_once("<<"))
        .map(|(_, rhs)| rhs)
        .or_else(|| {
            let lower = trimmed.to_ascii_lowercase();
            lower
                .rfind("received from")
                .map(|idx| &trimmed[idx + "received from".len()..])
        })?;

    for token in frame_slice.split_whitespace() {
        if let Some(bytes) = parse_colon_hex_token(token) {
            return Some(bytes);
        }
    }
    None
}

fn parse_paren_u8(text: &str) -> Option<u8> {
    let start = text.rfind('(')?;
    let end = text[start + 1..].find(')')? + start + 1;
    let inner = text[start + 1..end].trim();
    if let Some(hex) = inner.strip_prefix("0x").or_else(|| inner.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16).ok()
    } else if inner.chars().all(|c| c.is_ascii_hexdigit()) {
        u8::from_str_radix(inner, 16).ok()
    } else {
        None
    }
}

pub fn parse_cec_log_line(
    line: &str,
    last_pressed: Option<(InboundKey, u8)>,
) -> Option<InboundKeyEvent> {
    if let Some(frame) = parse_colon_hex_frame(line)
        && let Some(ev) = parse_cec_frame(&frame, last_pressed)
    {
        return Some(ev);
    }

    let lower = line.to_ascii_lowercase();
    if lower.contains("user_control_pressed") {
        let after = lower.split_once("ui-cmd:").map(|(_, rhs)| rhs).unwrap_or(&lower);
        let ui_code = parse_paren_u8(after)?;
        let key = cec_ui_code_to_inbound_key(ui_code)?;
        return Some(InboundKeyEvent {
            source: InboundKeySource::HdmiCec,
            key,
            action: InboundKeyAction::Press,
            raw_code: u16::from(ui_code),
        });
    }
    if lower.contains("user_control_released") {
        let (key, ui_code) = last_pressed?;
        return Some(InboundKeyEvent {
            source: InboundKeySource::HdmiCec,
            key,
            action: InboundKeyAction::Release,
            raw_code: u16::from(ui_code),
        });
    }

    if let Some((_, rhs)) = lower.split_once("key pressed:") {
        let ui_code = parse_paren_u8(rhs)?;
        let key = cec_ui_code_to_inbound_key(ui_code)?;
        return Some(InboundKeyEvent {
            source: InboundKeySource::HdmiCec,
            key,
            action: InboundKeyAction::Press,
            raw_code: u16::from(ui_code),
        });
    }
    if let Some((_, rhs)) = lower.split_once("key released:") {
        if let Some(ui_code) = parse_paren_u8(rhs)
            && let Some(key) = cec_ui_code_to_inbound_key(ui_code)
        {
            return Some(InboundKeyEvent {
                source: InboundKeySource::HdmiCec,
                key,
                action: InboundKeyAction::Release,
                raw_code: u16::from(ui_code),
            });
        }
        let (key, ui_code) = last_pressed?;
        return Some(InboundKeyEvent {
            source: InboundKeySource::HdmiCec,
            key,
            action: InboundKeyAction::Release,
            raw_code: u16::from(ui_code),
        });
    }

    None
}

/// Stateful HDMI-CEC remote key decoder tracking press/repeat/release across frames and log lines.
#[derive(Debug, Default)]
pub struct CecKeyDecoder {
    last_pressed: Option<(InboundKey, u8)>,
}

impl CecKeyDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    fn apply_state(&mut self, mut ev: InboundKeyEvent) -> InboundKeyEvent {
        let code = ev.raw_code as u8;
        match ev.action {
            InboundKeyAction::Press => {
                if self.last_pressed == Some((ev.key, code)) {
                    ev.action = InboundKeyAction::Repeat;
                } else {
                    self.last_pressed = Some((ev.key, code));
                }
            }
            InboundKeyAction::Repeat => {
                self.last_pressed = Some((ev.key, code));
            }
            InboundKeyAction::Release => {
                self.last_pressed = None;
            }
        }
        ev
    }

    pub fn decode_frame(&mut self, frame: &[u8]) -> Option<InboundKeyEvent> {
        let ev = parse_cec_frame(frame, self.last_pressed)?;
        Some(self.apply_state(ev))
    }

    pub fn decode_log_line(&mut self, line: &str) -> Option<InboundKeyEvent> {
        let ev = parse_cec_log_line(line, self.last_pressed)?;
        Some(self.apply_state(ev))
    }

    pub fn decode_log_reader<R: BufRead>(&mut self, reader: R) -> io::Result<Vec<InboundKeyEvent>> {
        let mut events = Vec::new();
        for line in reader.lines() {
            let line = line?;
            if let Some(ev) = self.decode_log_line(&line) {
                events.push(ev);
            }
        }
        Ok(events)
    }
}

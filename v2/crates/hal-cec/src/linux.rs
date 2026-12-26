//! Pure-`std` Linux HDMI-CEC frame parser and `/dev/cec*` device probe.

use std::path::{Path, PathBuf};

use contracts::common::KeyCode;

use crate::{map_cec_keycode, CecError, CecInputPort};

/// HDMI-CEC opcode for User Control Pressed.
const CEC_OPCODE_USER_CONTROL_PRESSED: u8 = 0x44;

/// Parses a raw HDMI-CEC frame into a mapped [`KeyCode`].
///
/// Only frames with at least 3 bytes and opcode `0x44` (User Control Pressed)
/// at index 1 are decoded, delegating `frame[2]` to [`map_cec_keycode`].
pub fn parse_cec_frame(frame: &[u8]) -> Option<KeyCode> {
    if frame.len() < 3 || frame[1] != CEC_OPCODE_USER_CONTROL_PRESSED {
        return None;
    }
    map_cec_keycode(frame[2])
}

/// Linux `/dev/cec*` input adapter implementing [`CecInputPort`].
///
/// This pure-`std` implementation probes the device node path and returns
/// [`CecError::Unavailable`] when the path does not exist.
#[derive(Clone, Debug)]
pub struct LinuxCecInput {
    device_path: PathBuf,
}

impl LinuxCecInput {
    /// Probes `device_path`, returning [`CecError::Unavailable`] when it does not exist.
    pub fn probe(device_path: impl Into<PathBuf>) -> Result<Self, CecError> {
        let device_path = device_path.into();
        if !device_path.exists() {
            return Err(CecError::Unavailable {
                reason: format!("CEC device not found: {}", device_path.display()),
            });
        }
        Ok(Self { device_path })
    }

    /// Returns the probed device path.
    pub fn device_path(&self) -> &Path {
        &self.device_path
    }
}

impl CecInputPort for LinuxCecInput {
    fn poll_key(&self) -> Result<Option<KeyCode>, CecError> {
        if !self.device_path.exists() {
            return Err(CecError::Unavailable {
                reason: format!("CEC device not found: {}", self.device_path.display()),
            });
        }
        Ok(None)
    }
}

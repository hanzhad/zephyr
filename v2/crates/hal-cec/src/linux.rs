//! Pure-`std` Linux HDMI-CEC frame parser and `/dev/cec*` device adapter.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use contracts::common::KeyCode;

use crate::{map_cec_keycode, CecError, CecInputPort};

/// HDMI-CEC opcode for User Control Pressed.
const CEC_OPCODE_USER_CONTROL_PRESSED: u8 = 0x44;

/// Maximum HDMI-CEC message payload size in bytes (`<linux/cec.h>` `CEC_MAX_MSG_SIZE`).
const CEC_MAX_MSG_SIZE: usize = 16;

/// Linux `<fcntl.h>` open flag bits required when opening `/dev/cec*`.
pub const CEC_OPEN_FLAGS_RDWR_NONBLOCK: i32 = 0x802; // O_RDWR (0x2) | O_NONBLOCK (0x800)

/// Linux `<linux/cec.h>` `CEC_MODE_FOLLOWER` bit passed via `CEC_S_MODE`.
pub const CEC_MODE_FOLLOWER: u32 = 0x10;

/// Errors reported by [`CecFdApi::receive`] (`CEC_RECEIVE` ioctl).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CecReceiveError {
    /// Kernel reported `EAGAIN` / `EWOULDBLOCK` (no frame queued).
    Again,
    /// Device disappeared (`ENODEV` or `ENXIO`).
    Unavailable { errno: i32, reason: String },
    /// Any other ioctl failure errno.
    Io { errno: i32, reason: String },
}

/// Injectable fd/ioctl backend for `/dev/cec*` so unit tests never touch hardware.
pub trait CecFdApi: Send + Sync {
    /// Opens `path` with POSIX `flags` (`O_RDWR | O_NONBLOCK`), returning a file descriptor.
    fn open(&self, path: &Path, flags: i32) -> Result<i32, CecError>;
    /// Configures the device mode via `CEC_S_MODE`.
    fn set_mode(&self, fd: i32, mode: u32) -> Result<(), CecError>;
    /// Performs a non-blocking `CEC_RECEIVE` into `buf`, returning bytes written.
    fn receive(&self, fd: i32, buf: &mut [u8]) -> Result<usize, CecReceiveError>;
    /// Closes a previously opened file descriptor.
    fn close(&self, fd: i32);
}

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

struct CecFdHandle {
    api: Arc<dyn CecFdApi>,
    fd: i32,
}

impl Drop for CecFdHandle {
    fn drop(&mut self) {
        self.api.close(self.fd);
    }
}

/// Linux `/dev/cec*` input adapter implementing [`CecInputPort`].
///
/// Supports both path-only probing via [`Self::probe`] and non-blocking
/// `CEC_RECEIVE` polling via an injected [`CecFdApi`] backend ([`Self::with_fd_api`]).
#[derive(Clone)]
pub struct LinuxCecInput {
    device_path: PathBuf,
    fd_handle: Option<Arc<CecFdHandle>>,
}

impl fmt::Debug for LinuxCecInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinuxCecInput")
            .field("device_path", &self.device_path)
            .field("fd", &self.fd_handle.as_ref().map(|h| h.fd))
            .finish()
    }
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
        Ok(Self {
            device_path,
            fd_handle: None,
        })
    }

    /// Opens `device_path` via `api`, configures `CEC_S_MODE`, and polls via `CEC_RECEIVE`.
    pub fn with_fd_api(
        device_path: impl Into<PathBuf>,
        api: Arc<dyn CecFdApi>,
    ) -> Result<Self, CecError> {
        let device_path = device_path.into();
        let fd = api.open(&device_path, CEC_OPEN_FLAGS_RDWR_NONBLOCK)?;
        let handle = Arc::new(CecFdHandle { api, fd });
        handle.api.set_mode(handle.fd, CEC_MODE_FOLLOWER)?;
        Ok(Self {
            device_path,
            fd_handle: Some(handle),
        })
    }

    /// Returns the probed device path.
    pub fn device_path(&self) -> &Path {
        &self.device_path
    }
}

impl CecInputPort for LinuxCecInput {
    fn poll_key(&self) -> Result<Option<KeyCode>, CecError> {
        if let Some(ref handle) = self.fd_handle {
            let mut buf = [0u8; CEC_MAX_MSG_SIZE];
            return match handle.api.receive(handle.fd, &mut buf) {
                Ok(n) => {
                    let len = n.min(buf.len());
                    Ok(parse_cec_frame(&buf[..len]))
                }
                Err(CecReceiveError::Again) => Ok(None),
                Err(CecReceiveError::Unavailable { reason, .. }) => {
                    Err(CecError::Unavailable { reason })
                }
                Err(CecReceiveError::Io { reason, .. }) => Err(CecError::Io { reason }),
            };
        }

        if !self.device_path.exists() {
            return Err(CecError::Unavailable {
                reason: format!("CEC device not found: {}", self.device_path.display()),
            });
        }
        Ok(None)
    }
}

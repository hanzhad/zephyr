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

/// Linux `<linux/cec.h>` `CEC_MODE_INITIATOR` bit passed via `CEC_S_MODE`.
pub const CEC_MODE_INITIATOR: u32 = 0x01;

/// Linux `<linux/cec.h>` `CEC_MODE_FOLLOWER` bit passed via `CEC_S_MODE`.
pub const CEC_MODE_FOLLOWER: u32 = 0x10;

/// Combined `CEC_MODE_INITIATOR | CEC_MODE_FOLLOWER` mode required by `vc4_hdmi`.
pub const CEC_MODE_INITIATOR_FOLLOWER: u32 = CEC_MODE_INITIATOR | CEC_MODE_FOLLOWER;

/// Default Linux HDMI-CEC character device path.
pub const DEFAULT_CEC_DEVICE: &str = "/dev/cec0";

/// Linux `<linux/cec.h>` `CEC_S_MODE` ioctl request (`_IOW('a', 9, __u32)`).
pub const CEC_IOCTL_S_MODE: u64 = 0x4004_6109;

/// Linux `<linux/cec.h>` `CEC_RECEIVE` ioctl request (`_IOWR('a', 6, struct cec_msg)`).
pub const CEC_IOCTL_RECEIVE: u64 = 0xc038_6106;

/// ABI-compatible representation of Linux `<linux/cec.h>` `struct cec_msg` (56 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CecMsg {
    pub tx_ts: u64,
    pub rx_ts: u64,
    pub len: u32,
    pub timeout: u32,
    pub sequence: u32,
    pub flags: u32,
    pub msg: [u8; CEC_MAX_MSG_SIZE],
    pub reply: u8,
    pub rx_status: u8,
    pub tx_status: u8,
    pub tx_arb_lost_cnt: u8,
    pub tx_nack_cnt: u8,
    pub tx_low_drive_cnt: u8,
    pub tx_error_cnt: u8,
}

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

/// Real Linux `/dev/cec*` [`CecFdApi`] backed by `libc::open`, `libc::ioctl`, and `libc::close`.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Default)]
pub struct LinuxCecFdApi;

#[cfg(target_os = "linux")]
impl LinuxCecFdApi {
    fn set_mode_raw(fd: i32, mode: u32) -> Result<(), (i32, std::io::Error)> {
        let mode_val = mode;
        let rc = unsafe { libc::ioctl(fd, CEC_IOCTL_S_MODE as _, &mode_val) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            let errno = err.raw_os_error().unwrap_or(0);
            return Err((errno, err));
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
impl CecFdApi for LinuxCecFdApi {
    fn open(&self, path: &Path, flags: i32) -> Result<i32, CecError> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let c_path = CString::new(path.as_os_str().as_bytes()).map_err(|_| CecError::Io {
            reason: format!("CEC device path contains interior NUL: {}", path.display()),
        })?;
        let fd = unsafe { libc::open(c_path.as_ptr(), flags) };
        if fd < 0 {
            let err = std::io::Error::last_os_error();
            let errno = err.raw_os_error().unwrap_or(0);
            let reason = format!(
                "failed to open CEC device {} (errno={errno}): {err}",
                path.display()
            );
            return match errno {
                libc::ENOENT | libc::ENODEV | libc::ENXIO | libc::EACCES | libc::EPERM => {
                    Err(CecError::Unavailable { reason })
                }
                _ => Err(CecError::Io { reason }),
            };
        }
        Ok(fd)
    }

    fn set_mode(&self, fd: i32, mode: u32) -> Result<(), CecError> {
        Self::set_mode_raw(fd, mode).map_err(|(errno, err)| {
            let reason = format!("CEC_S_MODE failed (errno={errno}): {err}");
            match errno {
                libc::ENODEV | libc::ENXIO => CecError::Unavailable { reason },
                _ => CecError::Io { reason },
            }
        })
    }

    fn receive(&self, fd: i32, buf: &mut [u8]) -> Result<usize, CecReceiveError> {
        let mut msg = CecMsg::default();
        let rc = unsafe { libc::ioctl(fd, CEC_IOCTL_RECEIVE as _, &mut msg) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            let errno = err.raw_os_error().unwrap_or(0);
            if errno == libc::EAGAIN || errno == libc::EWOULDBLOCK {
                return Err(CecReceiveError::Again);
            }
            return match errno {
                libc::ENODEV | libc::ENXIO => Err(CecReceiveError::Unavailable {
                    errno,
                    reason: format!("CEC_RECEIVE device unavailable (errno={errno}): {err}"),
                }),
                _ => Err(CecReceiveError::Io {
                    errno,
                    reason: format!("CEC_RECEIVE failed (errno={errno}): {err}"),
                }),
            };
        }
        let len = (msg.len as usize).min(CEC_MAX_MSG_SIZE).min(buf.len());
        buf[..len].copy_from_slice(&msg.msg[..len]);
        Ok(len)
    }

    fn close(&self, fd: i32) {
        if fd >= 0 {
            unsafe {
                libc::close(fd);
            }
        }
    }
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
/// Opens `/dev/cec*` via [`LinuxCecFdApi`] on Linux ([`Self::open`], [`Self::probe`]),
/// or accepts an injected [`CecFdApi`] backend via [`Self::with_fd_api`] for tests.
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
    /// Opens `device_path` using the real Linux `/dev/cec*` [`LinuxCecFdApi`] backend.
    ///
    /// Returns [`CecError::Unavailable`] when the device does not exist, lacks permissions,
    /// or when running on a non-Linux platform.
    pub fn open(device_path: impl Into<PathBuf>) -> Result<Self, CecError> {
        let device_path = device_path.into();
        #[cfg(target_os = "linux")]
        {
            Self::with_fd_api(device_path, Arc::new(LinuxCecFdApi))
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(CecError::Unavailable {
                reason: format!(
                    "Linux CEC backend unavailable on this platform for {}",
                    device_path.display()
                ),
            })
        }
    }

    /// Probes `device_path`, opening it via [`LinuxCecFdApi`] on Linux.
    ///
    /// Returns [`CecError::Unavailable`] when the device does not exist or cannot be opened.
    /// If the path exists as a non-CEC file (`CEC_S_MODE` returns `ENOTTY`), the opened fd is
    /// closed and a path-only handle is returned for compatibility with headless tests.
    pub fn probe(device_path: impl Into<PathBuf>) -> Result<Self, CecError> {
        let device_path = device_path.into();
        if !device_path.exists() {
            return Err(CecError::Unavailable {
                reason: format!("CEC device not found: {}", device_path.display()),
            });
        }

        #[cfg(target_os = "linux")]
        {
            let api: Arc<dyn CecFdApi> = Arc::new(LinuxCecFdApi);
            let fd = api.open(&device_path, CEC_OPEN_FLAGS_RDWR_NONBLOCK)?;
            let handle = Arc::new(CecFdHandle { api, fd });
            match LinuxCecFdApi::set_mode_raw(handle.fd, CEC_MODE_INITIATOR_FOLLOWER) {
                Ok(()) => Ok(Self {
                    device_path,
                    fd_handle: Some(handle),
                }),
                Err((errno, _)) if errno == libc::ENOTTY => {
                    drop(handle);
                    Ok(Self {
                        device_path,
                        fd_handle: None,
                    })
                }
                Err((errno, err)) => {
                    let reason = format!("CEC_S_MODE failed (errno={errno}): {err}");
                    match errno {
                        libc::ENODEV | libc::ENXIO => Err(CecError::Unavailable { reason }),
                        _ => Err(CecError::Io { reason }),
                    }
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Ok(Self {
                device_path,
                fd_handle: None,
            })
        }
    }

    /// Opens `device_path` via `api`, configures `CEC_S_MODE`, and polls via `CEC_RECEIVE`.
    pub fn with_fd_api(
        device_path: impl Into<PathBuf>,
        api: Arc<dyn CecFdApi>,
    ) -> Result<Self, CecError> {
        let device_path = device_path.into();
        let fd = api.open(&device_path, CEC_OPEN_FLAGS_RDWR_NONBLOCK)?;
        let handle = Arc::new(CecFdHandle { api, fd });
        handle.api.set_mode(handle.fd, CEC_MODE_INITIATOR_FOLLOWER)?;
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

//! Acceptance tests for Wave 1 slice H2: `hal-cec` `/dev/cec0` non-blocking ioctl read.
//!
//! Expected public API additions to `hal_cec` (re-exported from crate root):
//!
//! ```rust
//! use std::path::{Path, PathBuf};
//! use std::sync::Arc;
//! use contracts::common::KeyCode;
//! use crate::CecError;
//!
//! /// Linux `<fcntl.h>` open flag bits required when opening `/dev/cec*`.
//! pub const CEC_OPEN_FLAGS_RDWR_NONBLOCK: i32 = 0x802; // O_RDWR (0x2) | O_NONBLOCK (0x800)
//!
//! /// Linux `<linux/cec.h>` `CEC_MODE_FOLLOWER` bit passed via `CEC_S_MODE`.
//! pub const CEC_MODE_FOLLOWER: u32 = 0x10;
//!
//! /// Errors reported by [`CecFdApi::receive`] (`CEC_RECEIVE` ioctl).
//! #[derive(Clone, Debug, PartialEq, Eq)]
//! pub enum CecReceiveError {
//!     /// Kernel reported `EAGAIN` / `EWOULDBLOCK` (no frame queued).
//!     Again,
//!     /// Device disappeared (`ENODEV` or `ENXIO`).
//!     Unavailable { errno: i32, reason: String },
//!     /// Any other ioctl failure errno.
//!     Io { errno: i32, reason: String },
//! }
//!
//! /// Injectable fd/ioctl backend for `/dev/cec*` so unit tests never touch hardware.
//! pub trait CecFdApi: Send + Sync {
//!     /// Opens `path` with POSIX `flags` (`O_RDWR | O_NONBLOCK`), returning a file descriptor.
//!     fn open(&self, path: &Path, flags: i32) -> Result<i32, CecError>;
//!     /// Configures the device mode via `CEC_S_MODE`.
//!     fn set_mode(&self, fd: i32, mode: u32) -> Result<(), CecError>;
//!     /// Performs a non-blocking `CEC_RECEIVE` into `buf`, returning bytes written.
//!     fn receive(&self, fd: i32, buf: &mut [u8]) -> Result<usize, CecReceiveError>;
//!     /// Closes a previously opened file descriptor.
//!     fn close(&self, fd: i32);
//! }
//!
//! impl LinuxCecInput {
//!     /// Opens `device_path` via `api`, configures `CEC_S_MODE`, and polls via `CEC_RECEIVE`.
//!     pub fn with_fd_api(
//!         device_path: impl Into<PathBuf>,
//!         api: Arc<dyn CecFdApi>,
//!     ) -> Result<Self, CecError>;
//! }
//! ```

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use contracts::common::KeyCode;
use hal_cec::{
    CecError, CecFdApi, CecInputPort, CecReceiveError, LinuxCecInput, CEC_MODE_FOLLOWER,
    CEC_OPEN_FLAGS_RDWR_NONBLOCK,
};

const FAKE_FD: i32 = 42;
const ERRNO_ENXIO: i32 = 6;
const ERRNO_ENODEV: i32 = 19;
const ERRNO_EIO: i32 = 5;

#[derive(Default)]
struct MockCecState {
    open_calls: Vec<(PathBuf, i32)>,
    set_mode_calls: Vec<(i32, u32)>,
    receive_calls: Vec<i32>,
    close_calls: Vec<i32>,
    open_error: Option<CecError>,
    set_mode_error: Option<CecError>,
    receive_queue: VecDeque<Result<Vec<u8>, CecReceiveError>>,
}

struct MockCecFdApi {
    state: Arc<Mutex<MockCecState>>,
}

impl MockCecFdApi {
    fn new() -> (Arc<Self>, Arc<Mutex<MockCecState>>) {
        let state = Arc::new(Mutex::new(MockCecState::default()));
        (
            Arc::new(Self {
                state: Arc::clone(&state),
            }),
            state,
        )
    }
}

impl CecFdApi for MockCecFdApi {
    fn open(&self, path: &Path, flags: i32) -> Result<i32, CecError> {
        let mut s = self.state.lock().expect("mock mutex poisoned");
        s.open_calls.push((path.to_path_buf(), flags));
        if let Some(err) = s.open_error.clone() {
            return Err(err);
        }
        Ok(FAKE_FD)
    }

    fn set_mode(&self, fd: i32, mode: u32) -> Result<(), CecError> {
        let mut s = self.state.lock().expect("mock mutex poisoned");
        s.set_mode_calls.push((fd, mode));
        if let Some(err) = s.set_mode_error.clone() {
            return Err(err);
        }
        Ok(())
    }

    fn receive(&self, fd: i32, buf: &mut [u8]) -> Result<usize, CecReceiveError> {
        let mut s = self.state.lock().expect("mock mutex poisoned");
        s.receive_calls.push(fd);
        match s.receive_queue.pop_front() {
            Some(Ok(frame)) => {
                let len = frame.len().min(buf.len());
                buf[..len].copy_from_slice(&frame[..len]);
                Ok(len)
            }
            Some(Err(err)) => Err(err),
            None => Err(CecReceiveError::Again),
        }
    }

    fn close(&self, fd: i32) {
        let mut s = self.state.lock().expect("mock mutex poisoned");
        s.close_calls.push(fd);
    }
}

#[test]
fn with_fd_api_opens_rdwr_nonblock_and_sets_follower_mode() {
    let (api, state) = MockCecFdApi::new();
    let input = LinuxCecInput::with_fd_api("/dev/cec0", api)
        .expect("with_fd_api should succeed when open and set_mode succeed");

    {
        let s = state.lock().expect("mock mutex poisoned");
        assert_eq!(s.open_calls.len(), 1, "expected exactly one open call");
        assert_eq!(s.open_calls[0].0, Path::new("/dev/cec0"));
        assert_eq!(
            s.open_calls[0].1, CEC_OPEN_FLAGS_RDWR_NONBLOCK,
            "expected O_RDWR | O_NONBLOCK flags"
        );
        assert_eq!(
            s.set_mode_calls.len(),
            1,
            "expected exactly one CEC_S_MODE call"
        );
        assert_eq!(s.set_mode_calls[0].0, FAKE_FD);
        assert_ne!(
            s.set_mode_calls[0].1 & CEC_MODE_FOLLOWER,
            0,
            "expected CEC_S_MODE to include CEC_MODE_FOLLOWER bit"
        );
    }

    drop(input);
    let s = state.lock().expect("mock mutex poisoned");
    assert_eq!(s.close_calls, vec![FAKE_FD], "expected Drop to close fd");
}

#[test]
fn with_fd_api_set_mode_failure_closes_fd_and_propagates_error() {
    let (api, state) = MockCecFdApi::new();
    state.lock().expect("mock mutex poisoned").set_mode_error = Some(CecError::Io {
        reason: "CEC_S_MODE failed".into(),
    });

    let err = LinuxCecInput::with_fd_api("/dev/cec0", api)
        .expect_err("expected set_mode error to propagate");
    assert!(
        matches!(err, CecError::Io { .. }),
        "expected CecError::Io, got {err:?}"
    );

    let s = state.lock().expect("mock mutex poisoned");
    assert_eq!(
        s.close_calls,
        vec![FAKE_FD],
        "expected opened fd to be closed on CEC_S_MODE failure"
    );
}

#[test]
fn poll_key_maps_eagain_to_ok_none_and_invokes_receive_path() {
    let (api, state) = MockCecFdApi::new();
    state
        .lock()
        .expect("mock mutex poisoned")
        .receive_queue
        .push_back(Err(CecReceiveError::Again));

    let input = LinuxCecInput::with_fd_api("/dev/cec0", api).expect("open should succeed");
    assert_eq!(input.poll_key(), Ok(None));
    assert_eq!(input.poll_key(), Ok(None));

    let s = state.lock().expect("mock mutex poisoned");
    assert_eq!(
        s.receive_calls,
        vec![FAKE_FD, FAKE_FD],
        "poll_key must call CecFdApi::receive on every poll instead of returning hardcoded Ok(None)"
    );
}

#[test]
fn poll_key_maps_enodev_and_enxio_to_unavailable() {
    for errno in [ERRNO_ENODEV, ERRNO_ENXIO] {
        let (api, state) = MockCecFdApi::new();
        state
            .lock()
            .expect("mock mutex poisoned")
            .receive_queue
            .push_back(Err(CecReceiveError::Unavailable {
                errno,
                reason: format!("device gone (errno={errno})"),
            }));

        let input = LinuxCecInput::with_fd_api("/dev/cec0", api).expect("open should succeed");
        match input.poll_key() {
            Err(CecError::Unavailable { reason }) => {
                assert!(
                    !reason.is_empty(),
                    "expected non-empty unavailable reason for errno {errno}"
                );
            }
            other => panic!("expected CecError::Unavailable for errno {errno}, got {other:?}"),
        }
    }
}

#[test]
fn poll_key_maps_other_receive_io_error_to_cec_io_error() {
    let (api, state) = MockCecFdApi::new();
    state
        .lock()
        .expect("mock mutex poisoned")
        .receive_queue
        .push_back(Err(CecReceiveError::Io {
            errno: ERRNO_EIO,
            reason: "input/output error".into(),
        }));

    let input = LinuxCecInput::with_fd_api("/dev/cec0", api).expect("open should succeed");
    match input.poll_key() {
        Err(CecError::Io { reason }) => {
            assert!(
                !reason.is_empty(),
                "expected non-empty io error reason for EIO"
            );
        }
        other => panic!("expected CecError::Io for EIO, got {other:?}"),
    }
}

#[test]
fn poll_key_delivers_frames_into_parse_cec_frame_for_remote_keys() {
    let (api, state) = MockCecFdApi::new();
    // Standard HDMI-CEC User Control Pressed opcode (0x44) at frame[1], key code at frame[2].
    // Note: `contracts::common::KeyCode` has no `Stop` variant, so Stop (0x45) maps to None.
    let frames_and_expected: &[(&[u8], Option<KeyCode>, &str)] = &[
        (&[0x04, 0x44, 0x0D], Some(KeyCode::Back), "Back"),
        (&[0x04, 0x44, 0x01], Some(KeyCode::Up), "Up"),
        (&[0x04, 0x44, 0x02], Some(KeyCode::Down), "Down"),
        (&[0x04, 0x44, 0x03], Some(KeyCode::Left), "Left"),
        (&[0x04, 0x44, 0x04], Some(KeyCode::Right), "Right"),
        (&[0x04, 0x44, 0x00], Some(KeyCode::Select), "Select"),
        (&[0x04, 0x44, 0x44], Some(KeyCode::PlayPause), "Play"),
        (&[0x04, 0x44, 0x46], Some(KeyCode::PlayPause), "Pause"),
        (&[0x04, 0x44, 0x45], None, "Stop"),
    ];

    {
        let mut s = state.lock().expect("mock mutex poisoned");
        for (frame, _, _) in frames_and_expected {
            s.receive_queue.push_back(Ok(frame.to_vec()));
        }
    }

    let input = LinuxCecInput::with_fd_api("/dev/cec0", api).expect("open should succeed");
    for (frame, expected, label) in frames_and_expected {
        assert_eq!(
            input.poll_key(),
            Ok(*expected),
            "expected CEC frame {frame:02X?} ({label}) to yield {expected:?}"
        );
    }

    let s = state.lock().expect("mock mutex poisoned");
    assert_eq!(
        s.receive_calls.len(),
        frames_and_expected.len(),
        "expected one receive call per poll_key invocation"
    );
}

#[test]
fn poll_key_ignores_short_and_non_user_control_frames() {
    let (api, state) = MockCecFdApi::new();
    {
        let mut s = state.lock().expect("mock mutex poisoned");
        s.receive_queue.push_back(Ok(vec![0x04, 0x44]));
        s.receive_queue.push_back(Ok(vec![0x04, 0x36, 0x00]));
        s.receive_queue.push_back(Ok(vec![0x04, 0x44, 0x01]));
    }

    let input = LinuxCecInput::with_fd_api("/dev/cec0", api).expect("open should succeed");
    assert_eq!(input.poll_key(), Ok(None));
    assert_eq!(input.poll_key(), Ok(None));
    assert_eq!(input.poll_key(), Ok(Some(KeyCode::Up)));
    assert_eq!(input.poll_key(), Ok(None));
}
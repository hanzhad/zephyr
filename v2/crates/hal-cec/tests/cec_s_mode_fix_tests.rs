//! Tests for real-Pi `vc4_hdmi` `CEC_S_MODE` fix (`CEC_MODE_INITIATOR | CEC_MODE_FOLLOWER`)
//! and default CEC device path constant.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hal_cec::{
    CecError, CecFdApi, CecReceiveError, LinuxCecInput, CEC_MODE_FOLLOWER, CEC_MODE_INITIATOR,
    CEC_MODE_INITIATOR_FOLLOWER, CEC_OPEN_FLAGS_RDWR_NONBLOCK, DEFAULT_CEC_DEVICE,
};

const FAKE_FD: i32 = 42;

#[derive(Default)]
struct RecordingCecState {
    open_calls: Vec<(PathBuf, i32)>,
    set_mode_calls: Vec<(i32, u32)>,
    close_calls: Vec<i32>,
}

struct RecordingCecFdApi {
    state: Arc<Mutex<RecordingCecState>>,
}

impl RecordingCecFdApi {
    fn new() -> (Arc<Self>, Arc<Mutex<RecordingCecState>>) {
        let state = Arc::new(Mutex::new(RecordingCecState::default()));
        (
            Arc::new(Self {
                state: Arc::clone(&state),
            }),
            state,
        )
    }
}

impl CecFdApi for RecordingCecFdApi {
    fn open(&self, path: &Path, flags: i32) -> Result<i32, CecError> {
        self.state
            .lock()
            .unwrap()
            .open_calls
            .push((path.to_path_buf(), flags));
        Ok(FAKE_FD)
    }

    fn set_mode(&self, fd: i32, mode: u32) -> Result<(), CecError> {
        self.state.lock().unwrap().set_mode_calls.push((fd, mode));
        Ok(())
    }

    fn receive(&self, _fd: i32, _buf: &mut [u8]) -> Result<usize, CecReceiveError> {
        Err(CecReceiveError::Again)
    }

    fn close(&self, fd: i32) {
        self.state.lock().unwrap().close_calls.push(fd);
    }
}

#[test]
fn cec_mode_initiator_and_follower_constants_match_linux_uapi() {
    assert_eq!(CEC_MODE_INITIATOR, 0x01);
    assert_eq!(CEC_MODE_FOLLOWER, 0x10);
    assert_eq!(CEC_MODE_INITIATOR_FOLLOWER, 0x11);
    assert_eq!(
        CEC_MODE_INITIATOR_FOLLOWER,
        CEC_MODE_INITIATOR | CEC_MODE_FOLLOWER
    );
}

#[test]
fn default_cec_device_is_dev_cec0() {
    assert_eq!(DEFAULT_CEC_DEVICE, "/dev/cec0");
}

#[test]
fn open_path_sets_initiator_plus_follower_mode_0x11() {
    let (api, state) = RecordingCecFdApi::new();
    let input = LinuxCecInput::with_fd_api(DEFAULT_CEC_DEVICE, api)
        .expect("with_fd_api should succeed with recording backend");

    {
        let recorded = state.lock().unwrap();
        assert_eq!(
            recorded.open_calls,
            vec![(
                PathBuf::from(DEFAULT_CEC_DEVICE),
                CEC_OPEN_FLAGS_RDWR_NONBLOCK
            )]
        );
        assert_eq!(recorded.set_mode_calls, vec![(FAKE_FD, 0x11)]);
        assert_eq!(
            recorded.set_mode_calls,
            vec![(FAKE_FD, CEC_MODE_INITIATOR_FOLLOWER)]
        );
    }

    drop(input);
    assert_eq!(state.lock().unwrap().close_calls, vec![FAKE_FD]);
}

//! Regression tests for PR #134 review fix: real `LinuxCecFdApi` ioctl backend.

use std::fs;
use std::mem::size_of;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use hal_cec::{
    CecError, CecFdApi, CecMsg, CecReceiveError, LinuxCecInput, CEC_IOCTL_RECEIVE,
    CEC_IOCTL_S_MODE, CEC_MODE_FOLLOWER, CEC_OPEN_FLAGS_RDWR_NONBLOCK,
};

fn unique_temp_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before unix epoch")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "zephyr-hal-cec-fix134-{label}-{}-{nanos}",
        std::process::id()
    ))
}

#[test]
fn cec_ioctl_constants_and_msg_layout_match_linux_uapi() {
    assert_eq!(size_of::<CecMsg>(), 56, "struct cec_msg must be 56 bytes");
    // _IOW('a', 9, __u32)
    let expected_s_mode = (1u64 << 30) | (4u64 << 16) | ((b'a' as u64) << 8) | 9u64;
    assert_eq!(CEC_IOCTL_S_MODE, expected_s_mode);
    assert_eq!(CEC_IOCTL_S_MODE, 0x4004_6109);

    // _IOWR('a', 6, struct cec_msg)
    let expected_receive =
        (3u64 << 30) | ((size_of::<CecMsg>() as u64) << 16) | ((b'a' as u64) << 8) | 6u64;
    assert_eq!(CEC_IOCTL_RECEIVE, expected_receive);
    assert_eq!(CEC_IOCTL_RECEIVE, 0xc038_6106);

    assert_eq!(CEC_MODE_FOLLOWER, 0x10);
    assert_eq!(CEC_OPEN_FLAGS_RDWR_NONBLOCK, 0x802);
}

#[test]
fn linux_cec_input_open_missing_device_returns_unavailable() {
    let missing = unique_temp_path("open-missing");
    assert!(!missing.exists());

    match LinuxCecInput::open(&missing) {
        Err(CecError::Unavailable { reason }) => {
            assert!(!reason.is_empty(), "expected non-empty unavailable reason");
        }
        other => panic!("expected Err(CecError::Unavailable), got {other:?}"),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_cec_fd_api_constants_and_non_cec_file_behavior() {
    use hal_cec::LinuxCecFdApi;

    assert_eq!(
        CEC_OPEN_FLAGS_RDWR_NONBLOCK,
        libc::O_RDWR | libc::O_NONBLOCK
    );

    let api = LinuxCecFdApi;

    // Missing path -> Unavailable
    let missing = unique_temp_path("api-missing");
    match api.open(&missing, CEC_OPEN_FLAGS_RDWR_NONBLOCK) {
        Err(CecError::Unavailable { reason }) => assert!(!reason.is_empty()),
        other => panic!("expected Unavailable for missing path, got {other:?}"),
    }

    // Regular temp file -> open succeeds, CEC_S_MODE and CEC_RECEIVE fail with ENOTTY,
    // and LinuxCecInput::open propagates the ioctl error while closing the fd.
    let regular = unique_temp_path("api-regular");
    fs::File::create(&regular).expect("create temp file");

    let fd = api
        .open(&regular, CEC_OPEN_FLAGS_RDWR_NONBLOCK)
        .expect("open regular temp file should succeed");
    assert!(fd >= 0);

    match api.set_mode(fd, CEC_MODE_FOLLOWER) {
        Err(CecError::Io { reason }) => {
            assert!(
                reason.contains(&format!("errno={}", libc::ENOTTY)),
                "expected ENOTTY in reason, got {reason}"
            );
        }
        other => panic!("expected CecError::Io(ENOTTY) from set_mode, got {other:?}"),
    }

    let mut buf = [0u8; 16];
    match api.receive(fd, &mut buf) {
        Err(CecReceiveError::Io { errno, .. }) => assert_eq!(errno, libc::ENOTTY),
        other => panic!("expected CecReceiveError::Io(ENOTTY) from receive, got {other:?}"),
    }

    api.close(fd);

    match LinuxCecInput::open(&regular) {
        Err(CecError::Io { reason }) => {
            assert!(
                reason.contains(&format!("errno={}", libc::ENOTTY)),
                "expected ENOTTY from LinuxCecInput::open on non-CEC file, got {reason}"
            );
        }
        other => panic!("expected CecError::Io from LinuxCecInput::open, got {other:?}"),
    }

    let _ = fs::remove_file(&regular);
}

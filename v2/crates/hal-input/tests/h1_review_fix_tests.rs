//! Regression tests for PR #130 review finding on `O_NONBLOCK_FLAG`.

#[cfg(target_os = "linux")]
mod linux_tests {
    use std::ffi::CString;
    use std::fs::{self, OpenOptions};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use hal_input::{EvdevInputPort, LinuxEvdevInput, O_NONBLOCK_FLAG};

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn o_nonblock_flag_matches_libc_definition() {
        assert_eq!(O_NONBLOCK_FLAG, libc::O_NONBLOCK);
    }

    #[test]
    fn fifo_open_and_poll_are_nonblocking() {
        let dir = make_temp_dir("hal-input-nonblock-fifo");
        let fifo_path = dir.join("event0");
        let c_path = CString::new(fifo_path.as_os_str().as_bytes()).expect("valid CString path");

        let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
        assert_eq!(rc, 0, "mkfifo failed: {}", std::io::Error::last_os_error());

        let fifo_file = OpenOptions::new()
            .read(true)
            .custom_flags(O_NONBLOCK_FLAG)
            .open(&fifo_path)
            .expect("opening FIFO with O_NONBLOCK_FLAG must succeed without a writer");
        let flags = unsafe { libc::fcntl(fifo_file.as_raw_fd(), libc::F_GETFL) };
        assert!(
            flags >= 0,
            "fcntl(F_GETFL) failed: {}",
            std::io::Error::last_os_error()
        );
        assert!(
            (flags & libc::O_NONBLOCK) != 0,
            "FIFO fd flags must include libc::O_NONBLOCK (got {flags:#x})"
        );
        drop(fifo_file);

        let input = LinuxEvdevInput::open(&fifo_path);
        assert!(
            input.is_ok(),
            "opening FIFO with O_NONBLOCK must succeed without a writer"
        );
        let input = input.expect("opening FIFO with O_NONBLOCK must succeed without a writer");
        assert_eq!(input.open_device_count(), 1);

        assert_eq!(
            input.next_key(),
            None,
            "reading an empty non-blocking FIFO must return None"
        );

        let _ = fs::remove_file(&fifo_path);
        let _ = fs::remove_dir(&dir);
    }
}

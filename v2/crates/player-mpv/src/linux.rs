//! Pure-`std` Linux JSON IPC driver for `mpv`.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::{MpvDriver, MpvError, DEFAULT_VOLUME};

const IPC_TIMEOUT: Duration = Duration::from_secs(5);
const SPAWN_POLL_INTERVAL: Duration = Duration::from_millis(15);

/// Linux `mpv` backend communicating over `mpv`'s newline-delimited JSON IPC Unix socket.
#[derive(Debug)]
pub struct LinuxMpvDriver {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    child: Option<Child>,
}

impl LinuxMpvDriver {
    /// Connects to an existing `mpv` JSON IPC Unix domain socket at `socket_path`.
    pub fn connect_ipc(socket_path: impl AsRef<Path>) -> Result<Self, MpvError> {
        let stream = UnixStream::connect(socket_path.as_ref()).map_err(|err| {
            MpvError::Driver(format!(
                "failed to connect to mpv IPC socket {}: {err}",
                socket_path.as_ref().display()
            ))
        })?;
        stream
            .set_read_timeout(Some(IPC_TIMEOUT))
            .map_err(|err| MpvError::Driver(format!("failed to set IPC read timeout: {err}")))?;
        stream
            .set_write_timeout(Some(IPC_TIMEOUT))
            .map_err(|err| MpvError::Driver(format!("failed to set IPC write timeout: {err}")))?;
        let writer = stream
            .try_clone()
            .map_err(|err| MpvError::Driver(format!("failed to clone mpv IPC socket: {err}")))?;
        Ok(Self {
            reader: BufReader::new(stream),
            writer,
            child: None,
        })
    }

    /// Spawns an `mpv`-compatible binary configured for ALSA HDMI audio and JSON IPC,
    /// waits for `socket_path` to accept connections up to `startup_timeout`, and
    /// terminates + reaps the child on startup timeout or [`Drop`].
    pub fn spawn(
        program: impl AsRef<Path>,
        socket_path: impl AsRef<Path>,
        audio_device: &str,
        startup_timeout: Duration,
    ) -> Result<Self, MpvError> {
        let socket_path = socket_path.as_ref();
        if socket_path.exists() {
            if UnixStream::connect(socket_path).is_ok() {
                return Err(MpvError::Driver(format!(
                    "mpv IPC socket {} is already in use",
                    socket_path.display()
                )));
            }
            fs::remove_file(socket_path).map_err(|err| {
                MpvError::Driver(format!(
                    "failed to remove stale mpv IPC socket {}: {err}",
                    socket_path.display()
                ))
            })?;
        }

        let mut ipc_arg = OsString::from("--input-ipc-server=");
        ipc_arg.push(socket_path.as_os_str());
        let audio_arg = format!("--audio-device=alsa/{audio_device}");

        let mut child = Command::new(program.as_ref())
            .arg("--idle")
            .arg("--no-terminal")
            .arg(ipc_arg)
            .arg("--ao=alsa")
            .arg(audio_arg)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| {
                MpvError::Driver(format!(
                    "failed to spawn mpv binary {}: {err}",
                    program.as_ref().display()
                ))
            })?;

        let deadline = Instant::now() + startup_timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return Err(MpvError::Driver(format!(
                        "mpv exited before IPC socket {} was ready: {status}",
                        socket_path.display()
                    )));
                }
                Ok(None) => {}
                Err(err) => {
                    terminate_and_reap(&mut child);
                    return Err(MpvError::Driver(format!(
                        "failed to poll mpv process status: {err}"
                    )));
                }
            }

            if let Ok(mut driver) = Self::connect_ipc(socket_path) {
                driver.child = Some(child);
                return Ok(driver);
            }

            let now = Instant::now();
            if now >= deadline {
                terminate_and_reap(&mut child);
                return Err(MpvError::Driver(format!(
                    "timed out after {startup_timeout:?} waiting for mpv IPC socket {}",
                    socket_path.display()
                )));
            }
            thread::sleep(SPAWN_POLL_INTERVAL.min(deadline - now));
        }
    }

    fn send_command(&mut self, payload: &str) -> Result<(), MpvError> {
        self.writer
            .write_all(payload.as_bytes())
            .and_then(|()| self.writer.write_all(b"\n"))
            .and_then(|()| self.writer.flush())
            .map_err(|err| MpvError::Driver(format!("failed to write mpv IPC command: {err}")))?;

        let mut line = String::new();
        loop {
            line.clear();
            let bytes = self
                .reader
                .read_line(&mut line)
                .map_err(|err| MpvError::Driver(format!("failed to read mpv IPC reply: {err}")))?;
            if bytes == 0 {
                return Err(MpvError::Driver(
                    "mpv IPC socket closed before reply".to_string(),
                ));
            }
            if let Some(reason) = extract_json_error(&line) {
                if reason == "success" {
                    return Ok(());
                }
                return Err(MpvError::Driver(format!("mpv IPC error: {reason}")));
            }
        }
    }
}

impl Drop for LinuxMpvDriver {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            terminate_and_reap(&mut child);
        }
    }
}

fn terminate_and_reap(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

impl MpvDriver for LinuxMpvDriver {
    fn load_file(&mut self, url: &str) -> Result<(), MpvError> {
        let escaped = escape_json_string(url);
        self.send_command(&format!("{{\"command\":[\"loadfile\",\"{escaped}\"]}}"))
    }

    fn set_paused(&mut self, paused: bool) -> Result<(), MpvError> {
        self.send_command(&format!(
            "{{\"command\":[\"set_property\",\"pause\",{paused}]}}"
        ))
    }

    fn seek_ms(&mut self, position_ms: u64) -> Result<(), MpvError> {
        let secs = position_ms / 1000;
        let millis = position_ms % 1000;
        self.send_command(&format!(
            "{{\"command\":[\"seek\",{secs}.{millis:03},\"absolute\"]}}"
        ))
    }

    fn set_volume(&mut self, volume: u8) -> Result<(), MpvError> {
        let clamped = volume.min(DEFAULT_VOLUME);
        self.send_command(&format!(
            "{{\"command\":[\"set_property\",\"volume\",{clamped}]}}"
        ))
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), MpvError> {
        self.send_command(&format!(
            "{{\"command\":[\"set_property\",\"mute\",{muted}]}}"
        ))
    }

    fn stop(&mut self) -> Result<(), MpvError> {
        self.send_command("{\"command\":[\"stop\"]}")
    }

    fn release_video_handle(&mut self) -> Result<(), MpvError> {
        Ok(())
    }
}

fn escape_json_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn extract_json_error(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('{') {
        return None;
    }

    let mut depth: usize = 0;
    let mut expecting_key = false;
    let mut chars = trimmed.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        match ch {
            '{' => {
                depth += 1;
                if depth == 1 {
                    expecting_key = true;
                }
            }
            '}' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                if depth == 0 {
                    return None;
                }
            }
            '[' => depth += 1,
            ']' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            ',' if depth == 1 => {
                expecting_key = true;
            }
            '"' => {
                let (key, consumed) = parse_json_string_at(&trimmed[idx..])?;
                let advance_to = idx + consumed;
                while let Some(&(next_idx, _)) = chars.peek() {
                    if next_idx < advance_to {
                        chars.next();
                    } else {
                        break;
                    }
                }
                if depth == 1 && expecting_key {
                    expecting_key = false;
                    let after_key = trimmed[advance_to..].trim_start();
                    if let Some(after_colon) = after_key.strip_prefix(':') {
                        let value = after_colon.trim_start();
                        if key == "error" && value.starts_with('"') {
                            return parse_json_string_at(value).map(|(s, _)| s);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_json_string_at(input: &str) -> Option<(String, usize)> {
    let mut chars = input.char_indices();
    if chars.next()?.1 != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some((idx, ch)) = chars.next() {
        match ch {
            '"' => return Some((out, idx + ch.len_utf8())),
            '\\' => match chars.next()?.1 {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\x08'),
                'f' => out.push('\x0c'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let mut hex = String::with_capacity(4);
                    for _ in 0..4 {
                        hex.push(chars.next()?.1);
                    }
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code)?);
                }
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_json_string_escapes_quotes_backslashes_and_controls() {
        assert_eq!(
            escape_json_string("https://example.com/a\"b\\c\nd"),
            "https://example.com/a\\\"b\\\\c\\nd"
        );
    }

    #[test]
    fn extract_json_error_reads_and_unescapes_reason() {
        assert_eq!(
            extract_json_error("{\"error\":\"success\"}"),
            Some("success".to_string())
        );
        assert_eq!(
            extract_json_error("{\"data\":null,\"error\":\"bad \\\"arg\\\"\"}"),
            Some("bad \"arg\"".to_string())
        );
        assert_eq!(extract_json_error("{\"event\":\"start-file\"}"), None);
    }

    #[test]
    fn extract_json_error_ignores_nested_error_keys() {
        assert_eq!(
            extract_json_error(r#"{"data":{"error":"not used"},"error":"success"}"#),
            Some("success".to_string())
        );
        assert_eq!(
            extract_json_error(
                r#"{"event":"property-change","name":"metadata","data":{"error":"unavailable"}}"#
            ),
            None
        );
    }

    #[test]
    fn spawn_rejects_preexisting_active_ipc_listener() {
        use std::os::unix::net::UnixListener;
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "mpv-active-sock-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        let sock_path = dir.join("mpv.sock");
        let _listener = UnixListener::bind(&sock_path).expect("bind preexisting listener");

        let err = LinuxMpvDriver::spawn(
            "/nonexistent/mpv",
            &sock_path,
            "CARD=HDMI,DEV=0",
            Duration::from_millis(200),
        )
        .expect_err("spawn must fail when IPC socket already has an active listener");

        assert!(
            matches!(err, MpvError::Driver(ref msg) if msg.contains("already in use")),
            "expected 'already in use' driver error, got: {err:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

//! Minimal `mpv` playback facade with dependency injection over [`MpvDriver`].

use std::error::Error;
use std::fmt;

#[cfg(target_os = "linux")]
pub mod linux;

pub mod libmpv;
pub mod render_bridge;

#[cfg(target_os = "linux")]
pub use linux::LinuxMpvDriver;
pub use contracts::provider::DrmScheme;
pub use libmpv::{LibMpvDriver, MpvApi};

/// Strips URL query strings and redacts common secret parameters and auth headers
/// from an `mpv` log line while preserving benign text.
pub fn redact_mpv_log_line(line: &str) -> String {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        let prev_is_ident = i > 0 && is_ident_byte(bytes[i - 1]);

        if !prev_is_ident {
            if let Some(scheme_len) = match_url_scheme(&bytes[i..]) {
                let mut end = i + scheme_len;
                let mut query_start = None;
                while end < len && !is_url_terminator(bytes[end]) {
                    if bytes[end] == b'?' && query_start.is_none() {
                        query_start = Some(end);
                    }
                    end += 1;
                }
                let keep_end = query_start.unwrap_or(end);
                out.push_str(&line[i..keep_end]);
                i = end;
                continue;
            }

            if let Some(header_len) = match_prefix_ci(&bytes[i..], &["authorization:", "cookie:"]) {
                out.push_str(&line[i..i + header_len]);
                let mut j = i + header_len;
                if j < len && bytes[j] == b' ' {
                    out.push(' ');
                    j += 1;
                }
                out.push_str("[REDACTED]");
                while j < len && bytes[j] != b'\r' && bytes[j] != b'\n' {
                    j += 1;
                }
                i = j;
                continue;
            }

            if let Some(bearer_len) = match_prefix_ci(&bytes[i..], &["bearer "]) {
                out.push_str(&line[i..i + bearer_len]);
                out.push_str("[REDACTED]");
                let mut j = i + bearer_len;
                while j < len && !is_value_terminator(bytes[j]) {
                    j += 1;
                }
                i = j;
                continue;
            }

            if let Some(param_len) =
                match_prefix_ci(&bytes[i..], &["token=", "sig=", "key=", "auth="])
            {
                out.push_str(&line[i..i + param_len]);
                out.push_str("[REDACTED]");
                let mut j = i + param_len;
                while j < len && !is_value_terminator(bytes[j]) {
                    j += 1;
                }
                i = j;
                continue;
            }
        }

        let ch = line[i..].chars().next().expect("valid UTF-8 boundary");
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_url_terminator(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'"' | b'\'' | b')' | b']' | b'>')
}

fn is_value_terminator(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'&' | b';' | b'"' | b'\'' | b')' | b']' | b'>')
}

fn match_url_scheme(slice: &[u8]) -> Option<usize> {
    match_prefix_ci(slice, &["https://", "http://"])
}

fn match_prefix_ci(slice: &[u8], prefixes: &[&str]) -> Option<usize> {
    for prefix in prefixes {
        let p = prefix.as_bytes();
        if slice.len() >= p.len() && slice[..p.len()].eq_ignore_ascii_case(p) {
            return Some(p.len());
        }
    }
    None
}

/// Default playback volume (0..=100).
pub const DEFAULT_VOLUME: u8 = 100;

/// High-level playback lifecycle state for [`MpvPlayer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    /// No active stream.
    Idle,
    /// A stream load for `generation` is in flight.
    Loading { generation: u64 },
    /// A stream for `generation` is actively playing.
    Playing { generation: u64 },
    /// A stream for `generation` is paused.
    Paused { generation: u64 },
}

/// Commands emitted by [`MpvPlayer`] to its underlying [`MpvDriver`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverCommand {
    /// Load a media URL into the backend.
    LoadFile(String),
    /// Pause (`true`) or resume (`false`) playback.
    SetPaused(bool),
    /// Seek to the given position in milliseconds.
    SeekMs(u64),
    /// Set playback volume clamped to `0..=100`.
    SetVolume(u8),
    /// Set mute state.
    SetMuted(bool),
    /// Stop current playback.
    Stop,
    /// Release any attached video surface/handle.
    ReleaseVideoHandle,
}

/// Stream descriptor carrying URL and DRM scheme for [`MpvPlayer::load_stream`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamSpec {
    pub url: String,
    pub drm_scheme: DrmScheme,
}

impl StreamSpec {
    /// Creates a new stream descriptor.
    pub fn new(url: impl Into<String>, drm_scheme: DrmScheme) -> Self {
        Self {
            url: url.into(),
            drm_scheme,
        }
    }
}

/// Errors returned by [`MpvPlayer`] and [`MpvDriver`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MpvError {
    /// An operation was attempted from an incompatible playback state.
    InvalidState {
        action: &'static str,
        state: PlaybackState,
    },
    /// A caller supplied an invalid input argument.
    InvalidInput(&'static str),
    /// The stream requires a DRM scheme unsupported on this target.
    DrmUnsupported(DrmScheme),
    /// The underlying driver reported an error.
    Driver(String),
}

impl fmt::Display for MpvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidState { action, state } => {
                write!(f, "cannot execute '{action}' while player is in state {state:?}")
            }
            Self::InvalidInput(msg) => write!(f, "invalid input: {msg}"),
            Self::DrmUnsupported(scheme) => write!(f, "unsupported DRM scheme: {scheme:?}"),
            Self::Driver(msg) => write!(f, "mpv driver error: {msg}"),
        }
    }
}

impl Error for MpvError {}

/// Typed driver port abstracting the underlying media playback engine.
pub trait MpvDriver {
    /// Starts loading `url`.
    fn load_file(&mut self, url: &str) -> Result<(), MpvError>;
    /// Sets the paused state.
    fn set_paused(&mut self, paused: bool) -> Result<(), MpvError>;
    /// Seeks to `position_ms`.
    fn seek_ms(&mut self, position_ms: u64) -> Result<(), MpvError>;
    /// Sets volume (0..=100).
    fn set_volume(&mut self, volume: u8) -> Result<(), MpvError>;
    /// Sets mute state.
    fn set_muted(&mut self, muted: bool) -> Result<(), MpvError>;
    /// Stops playback.
    fn stop(&mut self) -> Result<(), MpvError>;
    /// Releases the attached video handle, if any.
    fn release_video_handle(&mut self) -> Result<(), MpvError>;
    /// Requests a non-blocking stop; defaults to synchronous [`Self::stop`].
    fn stop_nonblocking(&mut self) -> Result<(), MpvError> {
        self.stop()
    }
    /// Hot-switches the live audio output device; no-op by default.
    fn set_audio_device(&mut self, _device: &str) -> Result<(), MpvError> {
        Ok(())
    }
}

/// In-memory fake implementation of [`MpvDriver`] for deterministic tests.
#[derive(Debug, Default, Clone)]
pub struct FakeMpvDriver {
    commands: Vec<DriverCommand>,
    active_url: Option<String>,
    video_handle_released: bool,
}

impl FakeMpvDriver {
    /// Creates a new fake driver with empty command history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns all commands recorded so far in emission order.
    pub fn commands(&self) -> &[DriverCommand] {
        &self.commands
    }

    /// Returns the currently loaded stream URL, if any.
    pub fn active_url(&self) -> Option<&str> {
        self.active_url.as_deref()
    }

    /// Returns whether [`MpvDriver::release_video_handle`] has been called since the last load.
    pub fn is_video_handle_released(&self) -> bool {
        self.video_handle_released
    }
}

impl MpvDriver for FakeMpvDriver {
    fn load_file(&mut self, url: &str) -> Result<(), MpvError> {
        self.active_url = Some(url.to_string());
        self.video_handle_released = false;
        self.commands.push(DriverCommand::LoadFile(url.to_string()));
        Ok(())
    }

    fn set_paused(&mut self, paused: bool) -> Result<(), MpvError> {
        self.commands.push(DriverCommand::SetPaused(paused));
        Ok(())
    }

    fn seek_ms(&mut self, position_ms: u64) -> Result<(), MpvError> {
        self.commands.push(DriverCommand::SeekMs(position_ms));
        Ok(())
    }

    fn set_volume(&mut self, volume: u8) -> Result<(), MpvError> {
        self.commands.push(DriverCommand::SetVolume(volume));
        Ok(())
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), MpvError> {
        self.commands.push(DriverCommand::SetMuted(muted));
        Ok(())
    }

    fn stop(&mut self) -> Result<(), MpvError> {
        self.active_url = None;
        self.commands.push(DriverCommand::Stop);
        Ok(())
    }

    fn release_video_handle(&mut self) -> Result<(), MpvError> {
        self.video_handle_released = true;
        self.commands.push(DriverCommand::ReleaseVideoHandle);
        Ok(())
    }
}

/// Playback facade managing generation-gated stream transitions over an [`MpvDriver`].
#[derive(Debug)]
pub struct MpvPlayer<D: MpvDriver> {
    driver: D,
    state: PlaybackState,
    generation: u64,
    video_handle: Option<u64>,
    volume: u8,
    muted: bool,
}

impl<D: MpvDriver> MpvPlayer<D> {
    /// Creates a new idle player wrapping `driver` with default audio settings.
    pub fn new(driver: D) -> Self {
        Self {
            driver,
            state: PlaybackState::Idle,
            generation: 0,
            video_handle: None,
            volume: DEFAULT_VOLUME,
            muted: false,
        }
    }

    /// Returns the current playback state.
    pub fn state(&self) -> PlaybackState {
        self.state
    }

    /// Returns the latest monotonically increasing load generation.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the currently attached video handle, if playback is ready.
    pub fn video_handle(&self) -> Option<u64> {
        self.video_handle
    }

    /// Returns the current clamped volume (`0..=100`).
    pub fn volume(&self) -> u8 {
        self.volume
    }

    /// Returns whether playback audio is muted.
    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// Returns a shared reference to the underlying driver.
    pub fn driver(&self) -> &D {
        &self.driver
    }

    /// Returns a mutable reference to the underlying driver.
    pub fn driver_mut(&mut self) -> &mut D {
        &mut self.driver
    }

    /// Loads `url`, advancing the generation counter and cancelling any prior pending load.
    pub fn load(&mut self, url: &str) -> Result<u64, MpvError> {
        if url.trim().is_empty() {
            return Err(MpvError::InvalidInput("stream URL must not be empty"));
        }

        let next_generation = self
            .generation
            .checked_add(1)
            .ok_or(MpvError::InvalidState {
                action: "load",
                state: self.state,
            })?;

        if self.video_handle.is_some() {
            self.driver.release_video_handle()?;
            self.video_handle = None;
            self.state = PlaybackState::Idle;
        }

        self.driver.load_file(url)?;
        self.generation = next_generation;
        self.state = PlaybackState::Loading {
            generation: next_generation,
        };
        Ok(next_generation)
    }

    /// Synchronously validates DRM support and loads `spec` with explicit `generation`.
    ///
    /// Rejects non-`None` DRM schemes immediately with [`MpvError::DrmUnsupported`]
    /// without invoking the underlying driver.
    pub fn load_stream(&mut self, spec: &StreamSpec, generation: u64) -> Result<(), MpvError> {
        if spec.drm_scheme != DrmScheme::None {
            return Err(MpvError::DrmUnsupported(spec.drm_scheme));
        }
        if spec.url.trim().is_empty() {
            return Err(MpvError::InvalidInput("stream URL must not be empty"));
        }
        if self.video_handle.is_some() {
            self.driver.release_video_handle()?;
            self.video_handle = None;
            self.state = PlaybackState::Idle;
        }
        self.driver.load_file(&spec.url)?;
        self.generation = generation;
        self.state = PlaybackState::Loading { generation };
        Ok(())
    }

    /// Handles a stream-ready callback from the driver.
    ///
    /// Returns `Ok(true)` if `generation` matches the active loading generation and the
    /// handle was attached, or `Ok(false)` if the event is stale or the player is no
    /// longer loading that generation.
    pub fn on_stream_ready(&mut self, generation: u64, video_handle: u64) -> Result<bool, MpvError> {
        if self.state != (PlaybackState::Loading { generation }) {
            return Ok(false);
        }

        self.video_handle = Some(video_handle);
        self.state = PlaybackState::Playing { generation };
        Ok(true)
    }

    /// Pauses active playback.
    pub fn pause(&mut self) -> Result<(), MpvError> {
        match self.state {
            PlaybackState::Playing { generation } => {
                self.driver.set_paused(true)?;
                self.state = PlaybackState::Paused { generation };
                Ok(())
            }
            state => Err(MpvError::InvalidState {
                action: "pause",
                state,
            }),
        }
    }

    /// Resumes paused playback.
    pub fn resume(&mut self) -> Result<(), MpvError> {
        match self.state {
            PlaybackState::Paused { generation } => {
                self.driver.set_paused(false)?;
                self.state = PlaybackState::Playing { generation };
                Ok(())
            }
            state => Err(MpvError::InvalidState {
                action: "resume",
                state,
            }),
        }
    }

    /// Seeks to `position_ms` while playing or paused.
    pub fn seek_ms(&mut self, position_ms: u64) -> Result<(), MpvError> {
        match self.state {
            PlaybackState::Playing { .. } | PlaybackState::Paused { .. } => {
                self.driver.seek_ms(position_ms)
            }
            state => Err(MpvError::InvalidState {
                action: "seek_ms",
                state,
            }),
        }
    }

    /// Sets volume, clamping values above `100` to `100`.
    pub fn set_volume(&mut self, volume: u8) -> Result<(), MpvError> {
        let clamped = volume.min(DEFAULT_VOLUME);
        self.driver.set_volume(clamped)?;
        self.volume = clamped;
        Ok(())
    }

    /// Updates mute state.
    pub fn set_muted(&mut self, muted: bool) -> Result<(), MpvError> {
        self.driver.set_muted(muted)?;
        self.muted = muted;
        Ok(())
    }

    /// Stops playback and cleanly releases any attached video handle.
    pub fn stop(&mut self) -> Result<(), MpvError> {
        self.driver.stop()?;
        self.video_handle = None;
        self.state = PlaybackState::Idle;
        self.driver.release_video_handle()
    }

    /// Stops playback without blocking, clearing any video handle and resetting to `Idle`.
    pub fn stop_nonblocking(&mut self) -> Result<(), MpvError> {
        self.driver.stop_nonblocking()?;
        self.video_handle = None;
        self.state = PlaybackState::Idle;
        self.driver.release_video_handle()
    }

    /// Hot-switches the live audio output device without stopping playback.
    pub fn set_audio_device(&mut self, device: &str) -> Result<(), MpvError> {
        self.driver.set_audio_device(device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default)]
    struct FailingDriver {
        fail_load: bool,
        fail_release: bool,
    }

    impl MpvDriver for FailingDriver {
        fn load_file(&mut self, _url: &str) -> Result<(), MpvError> {
            if self.fail_load {
                return Err(MpvError::Driver("load failed".to_string()));
            }
            Ok(())
        }

        fn set_paused(&mut self, _paused: bool) -> Result<(), MpvError> {
            Ok(())
        }

        fn seek_ms(&mut self, _position_ms: u64) -> Result<(), MpvError> {
            Ok(())
        }

        fn set_volume(&mut self, _volume: u8) -> Result<(), MpvError> {
            Ok(())
        }

        fn set_muted(&mut self, _muted: bool) -> Result<(), MpvError> {
            Ok(())
        }

        fn stop(&mut self) -> Result<(), MpvError> {
            Ok(())
        }

        fn release_video_handle(&mut self) -> Result<(), MpvError> {
            if self.fail_release {
                return Err(MpvError::Driver("release failed".to_string()));
            }
            Ok(())
        }
    }

    #[test]
    fn load_resets_state_to_idle_when_load_file_fails_after_release() {
        let mut player = MpvPlayer::new(FailingDriver::default());
        let gen1 = player.load("https://example.com/a.mp4").unwrap();
        assert!(player.on_stream_ready(gen1, 42).unwrap());
        assert_eq!(player.state(), PlaybackState::Playing { generation: gen1 });
        assert_eq!(player.video_handle(), Some(42));

        player.driver_mut().fail_load = true;
        let err = player.load("https://example.com/b.mp4").unwrap_err();
        assert_eq!(err, MpvError::Driver("load failed".to_string()));
        assert_eq!(player.video_handle(), None);
        assert_eq!(player.state(), PlaybackState::Idle);
    }

    #[test]
    fn stop_resets_state_and_handle_when_release_fails_after_stop() {
        let mut player = MpvPlayer::new(FailingDriver::default());
        let gen1 = player.load("https://example.com/a.mp4").unwrap();
        assert!(player.on_stream_ready(gen1, 77).unwrap());
        assert_eq!(player.state(), PlaybackState::Playing { generation: gen1 });
        assert_eq!(player.video_handle(), Some(77));

        player.driver_mut().fail_release = true;
        let err = player.stop().unwrap_err();
        assert_eq!(err, MpvError::Driver("release failed".to_string()));
        assert_eq!(player.video_handle(), None);
        assert_eq!(player.state(), PlaybackState::Idle);
    }

    #[test]
    fn redact_strips_commas_inside_url_query_and_kv_values() {
        let url_line = "Opening https://cdn.example.com/live/stream.m3u8?sig=abc,def";
        let url_redacted = redact_mpv_log_line(url_line);
        assert_eq!(
            url_redacted,
            "Opening https://cdn.example.com/live/stream.m3u8"
        );
        assert!(!url_redacted.contains("def"));

        let kv_line = "debug: token=abc,def";
        let kv_redacted = redact_mpv_log_line(kv_line);
        assert_eq!(kv_redacted, "debug: token=[REDACTED]");
        assert!(!kv_redacted.contains("def"));
    }
}

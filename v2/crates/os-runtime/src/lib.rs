//! Constructor-injected OS runtime facade over port traits only.
//!
//! Concrete hardware backends (`audio-hdmi`, `audio-jack`, `display-hdmi`,
//! `display-sim`, etc.) must be wired by the composition root, never depended
//! on by this crate.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Mutex;

use audio::AudioRouter;
use compositor::{Compositor, CompositorMode};
use contracts::common::{KeyCode, RectU32};
use contracts::display::SurfaceError;
use contracts::os::{AudioError, OsEvent};
use display::DisplayOutput;
use hal_cec::CecInputPort;
use hal_input::EvdevInputPort;
use hal_wifi::{NetworkStatus, WifiStatusPort};
use kernel_ports::{OsCommandPort, PlaySpec, PortError};
use player_mpv::{DrmScheme, MpvDriver, MpvError, MpvPlayer, PlaybackState, StreamSpec};

/// Maximum number of commands retained in the [`OsCommandPort`] queue.
pub const MAX_QUEUED_COMMANDS: usize = 256;

/// Errors produced by coordinated [`OsRuntime`] operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OsRuntimeError {
    /// Error from the audio router or active audio output sink.
    Audio(AudioError),
    /// Error from the mpv playback facade or underlying driver.
    Player(MpvError),
}

impl From<AudioError> for OsRuntimeError {
    fn from(err: AudioError) -> Self {
        Self::Audio(err)
    }
}

impl From<MpvError> for OsRuntimeError {
    fn from(err: MpvError) -> Self {
        Self::Player(err)
    }
}

impl fmt::Display for OsRuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Audio(err) => write!(f, "audio error: {err:?}"),
            Self::Player(err) => write!(f, "player error: {err:?}"),
        }
    }
}

impl std::error::Error for OsRuntimeError {}

/// Snapshot of system resource and thermal telemetry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TelemetrySnapshot {
    /// Available system memory in bytes.
    pub mem_available_bytes: u64,
    /// CPU temperature in millidegrees Celsius.
    pub cpu_temp_millic: i32,
    /// Hardware throttling bitmask (`0` when unthrottled).
    pub throttled_flags: u32,
}

/// Port providing host/device telemetry without coupling callers to OS files.
pub trait SystemTelemetryPort: Send + Sync {
    /// Captures a point-in-time telemetry snapshot.
    fn snapshot(&self) -> TelemetrySnapshot;
}

/// Deterministic stub implementation of [`SystemTelemetryPort`].
#[derive(Clone, Copy, Debug, Default)]
pub struct StubSystemTelemetry;

impl SystemTelemetryPort for StubSystemTelemetry {
    fn snapshot(&self) -> TelemetrySnapshot {
        TelemetrySnapshot {
            mem_available_bytes: 512 * 1024 * 1024,
            cpu_temp_millic: 45_000,
            throttled_flags: 0,
        }
    }
}

/// Playback command queued through [`OsCommandPort`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueuedOsCommand {
    /// Start playback with the given fenced specification.
    Play(PlaySpec),
    /// Stop playback matching `expected_gen`.
    Stop { expected_gen: u64 },
    /// Pause playback matching `expected_gen`.
    Pause { expected_gen: u64 },
    /// Resume playback matching `expected_gen`.
    Resume { expected_gen: u64 },
    /// Seek playback matching `expected_gen` to `position_sec`.
    Seek { expected_gen: u64, position_sec: u64 },
}

#[derive(Debug, Default)]
struct CommandQueueState {
    active_gen: Option<u64>,
    queue: VecDeque<QueuedOsCommand>,
}

impl CommandQueueState {
    fn check_gen(&self, expected_gen: u64) -> Result<(), PortError> {
        match self.active_gen {
            Some(active) if active == expected_gen => Ok(()),
            Some(active) => Err(PortError::Rejected {
                reason: format!("stale generation {expected_gen}, active is {active}"),
            }),
            None => Err(PortError::Rejected {
                reason: format!("no active playback for generation {expected_gen}"),
            }),
        }
    }

    fn push_bounded(&mut self, cmd: QueuedOsCommand) -> Result<(), PortError> {
        if self.queue.len() >= MAX_QUEUED_COMMANDS {
            return Err(PortError::Full);
        }
        self.queue.push_back(cmd);
        Ok(())
    }
}

/// Facade coordinating display composition, audio routing, media playback,
/// unified remote/keyboard input, and network status over OS port traits.
pub struct OsRuntime<D, P, C, I, W>
where
    D: DisplayOutput,
    P: MpvDriver,
    C: CecInputPort,
    I: EvdevInputPort,
    W: WifiStatusPort,
{
    compositor: Compositor<D>,
    audio: AudioRouter,
    player: MpvPlayer<P>,
    cec: C,
    input: I,
    wifi: W,
    commands: Mutex<CommandQueueState>,
}

impl<D, P, C, I, W> OsRuntime<D, P, C, I, W>
where
    D: DisplayOutput,
    P: MpvDriver,
    C: CecInputPort,
    I: EvdevInputPort,
    W: WifiStatusPort,
{
    /// Constructs a new [`OsRuntime`] from already-wired OS port components.
    pub fn new(
        compositor: Compositor<D>,
        audio: AudioRouter,
        player: MpvPlayer<P>,
        cec: C,
        input: I,
        wifi: W,
    ) -> Self {
        Self {
            compositor,
            audio,
            player,
            cec,
            input,
            wifi,
            commands: Mutex::new(CommandQueueState::default()),
        }
    }

    /// Returns a shared reference to the display compositor.
    pub fn compositor(&self) -> &Compositor<D> {
        &self.compositor
    }

    /// Returns a mutable reference to the display compositor.
    pub fn compositor_mut(&mut self) -> &mut Compositor<D> {
        &mut self.compositor
    }

    /// Returns a shared reference to the audio router.
    pub fn audio(&self) -> &AudioRouter {
        &self.audio
    }

    /// Returns a mutable reference to the audio router.
    pub fn audio_mut(&mut self) -> &mut AudioRouter {
        &mut self.audio
    }

    /// Returns a shared reference to the media player facade.
    pub fn player(&self) -> &MpvPlayer<P> {
        &self.player
    }

    /// Returns a mutable reference to the media player facade.
    pub fn player_mut(&mut self) -> &mut MpvPlayer<P> {
        &mut self.player
    }

    /// Returns a shared reference to the HDMI-CEC input port.
    pub fn cec(&self) -> &C {
        &self.cec
    }

    /// Returns a shared reference to the `evdev` input port.
    pub fn input(&self) -> &I {
        &self.input
    }

    /// Returns a shared reference to the Wi-Fi status port.
    pub fn wifi(&self) -> &W {
        &self.wifi
    }

    /// Polls the next canonical [`KeyCode`] from HDMI-CEC first, falling back
    /// to `evdev` input when CEC has no pending event or is unavailable.
    pub fn poll_key(&self) -> Option<KeyCode> {
        if let Ok(Some(key)) = self.cec.poll_key() {
            return Some(key);
        }
        self.input.next_key()
    }

    /// Presents a frame with `dirty_rects` through the compositor.
    pub fn present(&mut self, dirty_rects: &[RectU32]) -> Result<(), SurfaceError> {
        self.compositor.present(dirty_rects)
    }

    /// Sets volume (clamped to `0..=100`) on both the audio router and player.
    pub fn set_volume(&mut self, volume: u8) -> Result<(), OsRuntimeError> {
        let clamped = volume.min(100);
        self.audio.set_volume(clamped)?;
        self.player.set_volume(clamped)?;
        Ok(())
    }

    /// Sets mute state on both the audio router and player.
    pub fn set_muted(&mut self, muted: bool) -> Result<(), OsRuntimeError> {
        self.audio.set_muted(muted)?;
        self.player.set_muted(muted)?;
        Ok(())
    }

    /// Stops playback, releases the player's video handle, and always resets
    /// the compositor back to [`CompositorMode::UiOnly`] (HA-01).
    pub fn stop(&mut self) -> Result<(), MpvError> {
        let result = self.player.stop();
        self.compositor.set_mode(CompositorMode::UiOnly);
        result
    }

    /// Stops playback. When `immediate_ui_only` is `true`, transitions the compositor
    /// to [`CompositorMode::UiOnly`] and presents a frame with no video interop token
    /// strictly before calling [`MpvPlayer::stop_nonblocking`] (HA-01).
    ///
    /// Propagates compositor `exit_to_ui_only` errors without calling
    /// [`MpvPlayer::stop_nonblocking`].
    pub fn stop_playback(&mut self, immediate_ui_only: bool) -> Result<(), MpvError> {
        if immediate_ui_only {
            self.compositor
                .exit_to_ui_only(&[])
                .map_err(|err| MpvError::Driver(format!("exit_to_ui_only failed: {err:?}")))?;
            self.player.stop_nonblocking()
        } else {
            self.stop()
        }
    }

    /// Drains all queued [`OsCommandPort`] commands in FIFO order and applies
    /// them to the player and compositor, returning the number of commands applied.
    pub fn drain_commands(&mut self) -> Result<usize, MpvError> {
        let mut applied = 0usize;
        loop {
            let next = {
                let mut state = self
                    .commands
                    .lock()
                    .unwrap_or_else(|err| err.into_inner());
                state.queue.pop_front()
            };
            let Some(cmd) = next else {
                return Ok(applied);
            };
            let current_player_gen = match self.player.state() {
                PlaybackState::Idle => None,
                PlaybackState::Loading { generation }
                | PlaybackState::Playing { generation }
                | PlaybackState::Paused { generation } => Some(generation),
            };
            match cmd {
                QueuedOsCommand::Play(spec) => {
                    let stream = StreamSpec::new(spec.url, DrmScheme::None);
                    self.player.load_stream(&stream, spec.gen)?;
                    if let Some(sec) = spec.start_position_sec.filter(|&s| s > 0) {
                        self.player
                            .driver_mut()
                            .seek_ms(sec.saturating_mul(1000))?;
                    }
                }
                QueuedOsCommand::Stop { expected_gen } => {
                    if current_player_gen != Some(expected_gen) {
                        continue;
                    }
                    self.stop_playback(true)?;
                }
                QueuedOsCommand::Pause { expected_gen } => {
                    if current_player_gen != Some(expected_gen) {
                        continue;
                    }
                    if matches!(self.player.state(), PlaybackState::Playing { .. }) {
                        self.player.pause()?;
                    } else {
                        self.player.driver_mut().set_paused(true)?;
                    }
                }
                QueuedOsCommand::Resume { expected_gen } => {
                    if current_player_gen != Some(expected_gen) {
                        continue;
                    }
                    if matches!(self.player.state(), PlaybackState::Paused { .. }) {
                        self.player.resume()?;
                    } else {
                        self.player.driver_mut().set_paused(false)?;
                    }
                }
                QueuedOsCommand::Seek {
                    expected_gen,
                    position_sec,
                } => {
                    if current_player_gen != Some(expected_gen) {
                        continue;
                    }
                    let position_ms = position_sec.saturating_mul(1000);
                    if matches!(
                        self.player.state(),
                        PlaybackState::Playing { .. } | PlaybackState::Paused { .. }
                    ) {
                        self.player.seek_ms(position_ms)?;
                    } else {
                        self.player.driver_mut().seek_ms(position_ms)?;
                    }
                }
            }
            applied += 1;
        }
    }

    /// Handles loss of the active audio route by falling back to the next
    /// available route and hot-switching the player's audio device without
    /// stopping playback.
    pub fn handle_audio_route_lost(
        &mut self,
        reason: impl Into<String>,
    ) -> Result<Vec<OsEvent>, OsRuntimeError> {
        let events = self.audio.handle_route_lost(reason)?;
        if let Some(route) = self.audio.active_route() {
            self.player.set_audio_device(&route.device_id.0)?;
        }
        Ok(events)
    }

    /// Returns the current network status snapshot from the Wi-Fi port.
    pub fn network_status(&self) -> NetworkStatus {
        self.wifi.status()
    }
}

impl<D, P, C, I, W> OsCommandPort for OsRuntime<D, P, C, I, W>
where
    D: DisplayOutput,
    P: MpvDriver + Send + Sync,
    C: CecInputPort,
    I: EvdevInputPort,
    W: WifiStatusPort,
{
    fn play(&self, spec: PlaySpec) -> Result<(), PortError> {
        if spec.url.trim().is_empty() {
            return Err(PortError::Rejected {
                reason: "empty stream url".to_string(),
            });
        }
        if !spec.headers.is_empty() {
            return Err(PortError::Rejected {
                reason: "custom HTTP headers are not supported by mpv driver".to_string(),
            });
        }
        let mut state = self
            .commands
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let gen = spec.gen;
        state.push_bounded(QueuedOsCommand::Play(spec))?;
        state.active_gen = Some(gen);
        Ok(())
    }

    fn stop(&self, expected_gen: u64) -> Result<(), PortError> {
        let mut state = self
            .commands
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        state.check_gen(expected_gen)?;
        state.push_bounded(QueuedOsCommand::Stop { expected_gen })?;
        state.active_gen = None;
        Ok(())
    }

    fn pause(&self, expected_gen: u64) -> Result<(), PortError> {
        let mut state = self
            .commands
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        state.check_gen(expected_gen)?;
        state.push_bounded(QueuedOsCommand::Pause { expected_gen })
    }

    fn resume(&self, expected_gen: u64) -> Result<(), PortError> {
        let mut state = self
            .commands
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        state.check_gen(expected_gen)?;
        state.push_bounded(QueuedOsCommand::Resume { expected_gen })
    }

    fn seek(&self, expected_gen: u64, position_sec: u64) -> Result<(), PortError> {
        let mut state = self
            .commands
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        state.check_gen(expected_gen)?;
        state.push_bounded(QueuedOsCommand::Seek {
            expected_gen,
            position_sec,
        })
    }
}

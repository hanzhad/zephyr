//! Constructor-injected OS runtime facade over port traits only.
//!
//! Concrete hardware backends (`audio-hdmi`, `audio-jack`, `display-hdmi`,
//! `display-sim`, etc.) must be wired by the composition root, never depended
//! on by this crate.

use std::fmt;

use audio::AudioRouter;
use compositor::{Compositor, CompositorMode};
use contracts::common::{KeyCode, RectU32};
use contracts::display::SurfaceError;
use contracts::os::{AudioError, OsEvent};
use display::DisplayOutput;
use hal_cec::CecInputPort;
use hal_input::EvdevInputPort;
use hal_wifi::{NetworkStatus, WifiStatusPort};
use player_mpv::{MpvDriver, MpvError, MpvPlayer};

/// Errors produced by coordinated [`OsRuntime`] operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OsRuntimeError {
    /// Error from the audio router or active audio output sink.
    Audio(AudioError),
    /// Error from the mpv playback facade or underlying driver.
    Player(MpvError),
    /// Error from the display surface or compositor presentation path.
    Surface(SurfaceError),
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

impl From<SurfaceError> for OsRuntimeError {
    fn from(err: SurfaceError) -> Self {
        Self::Surface(err)
    }
}

impl fmt::Display for OsRuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Audio(err) => write!(f, "audio error: {err:?}"),
            Self::Player(err) => write!(f, "player error: {err:?}"),
            Self::Surface(err) => write!(f, "surface error: {err:?}"),
        }
    }
}

impl std::error::Error for OsRuntimeError {}

/// Read-only snapshot of host system telemetry metrics.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TelemetrySnapshot {
    pub cpu_percent: u8,
    pub memory_used_mb: u64,
    pub memory_total_mb: u64,
    pub uptime_secs: u64,
}

/// Read-only port for sampling system telemetry without coupling to OS probes.
pub trait SystemTelemetryPort: Send + Sync {
    /// Returns the latest telemetry snapshot.
    fn snapshot(&self) -> TelemetrySnapshot;
}

/// Zero-subprocess stub [`SystemTelemetryPort`] returning a deterministic snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StubSystemTelemetry {
    snapshot: TelemetrySnapshot,
}

impl StubSystemTelemetry {
    /// Creates a stub returning the provided snapshot.
    pub fn new(snapshot: TelemetrySnapshot) -> Self {
        Self { snapshot }
    }
}

impl SystemTelemetryPort for StubSystemTelemetry {
    fn snapshot(&self) -> TelemetrySnapshot {
        self.snapshot.clone()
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

    /// Stops playback. When `immediate_ui_only` is `true`, atomically exits the
    /// compositor to [`CompositorMode::UiOnly`] before calling `stop_nonblocking`,
    /// propagating any [`SurfaceError`] without stopping the player.
    pub fn stop_playback(&mut self, immediate_ui_only: bool) -> Result<(), OsRuntimeError> {
        if immediate_ui_only {
            self.compositor.exit_to_ui_only(&[])?;
            self.player.stop_nonblocking()?;
            Ok(())
        } else {
            self.stop()?;
            Ok(())
        }
    }

    /// Handles audio route loss by advancing the fallback chain and hot-switching
    /// the player's live audio device without stopping playback.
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

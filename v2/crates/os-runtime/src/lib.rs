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
use contracts::os::AudioError;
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

    /// Returns the current network status snapshot from the Wi-Fi port.
    pub fn network_status(&self) -> NetworkStatus {
        self.wifi.status()
    }
}

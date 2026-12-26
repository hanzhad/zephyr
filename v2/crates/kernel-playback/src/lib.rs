//! Pure playback and audio orchestration state machine over [`EventPublisher`].
//!
//! Enforces monotonic [`PlaybackGen`] fencing for playback lifecycle commands
//! and late stream-ready notifications, leaves [`AudioControlCmd`] gen-exempt,
//! and resets active playback to `Idle` on `KeyCode::Back` (`HA-01`).

use contracts::common::{DeviceId, KeyCode, PlaybackGen};
use contracts::kernel::{
    AudioControlCmd, AudioSnapshot, ClientCommand, CoreEvent, PlaybackPhase, PlaybackSnapshot,
};
use contracts::os::{AudioOutputKind, AudioRoute};
use kernel_ports::{EventPublisher, PortError};

/// Pure orchestration service managing playback lifecycle and audio mixer state.
pub struct PlaybackService<P: EventPublisher> {
    publisher: P,
    playback: PlaybackSnapshot,
    audio: AudioSnapshot,
    state_rev: u64,
}

impl<P: EventPublisher> PlaybackService<P> {
    /// Creates a new `PlaybackService` in the `Idle` state with `PlaybackGen(0)`.
    pub fn new(publisher: P) -> Self {
        Self {
            publisher,
            playback: PlaybackSnapshot {
                phase: PlaybackPhase::Idle,
                gen: PlaybackGen(0),
                media_id: None,
                position_sec: 0,
            },
            audio: AudioSnapshot {
                volume_pct: 100,
                muted: false,
                active_route: AudioRoute {
                    kind: AudioOutputKind::Preferred,
                    device_id: DeviceId("default".to_string()),
                    label: "Default".to_string(),
                },
                is_fallback: false,
            },
            state_rev: 0,
        }
    }

    /// Returns the current playback snapshot.
    pub fn snapshot(&self) -> &PlaybackSnapshot {
        &self.playback
    }

    /// Returns the current audio snapshot.
    pub fn audio_snapshot(&self) -> &AudioSnapshot {
        &self.audio
    }

    /// Handles a single [`ClientCommand`], publishing resulting events with
    /// strictly increasing `state_rev` values.
    pub fn handle_command(&mut self, cmd: ClientCommand) -> Result<(), PortError> {
        match cmd {
            ClientCommand::Play { media_id, gen } => {
                if gen <= self.playback.gen {
                    return Ok(());
                }
                self.playback.phase = PlaybackPhase::Resolving;
                self.playback.gen = gen;
                self.playback.media_id = Some(media_id);
                self.playback.position_sec = 0;
                self.publish_playback()
            }
            ClientCommand::Stop { expected_gen } => {
                if expected_gen != self.playback.gen || self.playback.phase == PlaybackPhase::Idle {
                    return Ok(());
                }
                self.reset_to_idle();
                self.publish_playback()
            }
            ClientCommand::Pause { expected_gen } => {
                if expected_gen != self.playback.gen
                    || self.playback.phase != PlaybackPhase::Playing
                {
                    return Ok(());
                }
                self.playback.phase = PlaybackPhase::Paused;
                self.publish_playback()
            }
            ClientCommand::Resume { expected_gen } => {
                if expected_gen != self.playback.gen || self.playback.phase != PlaybackPhase::Paused
                {
                    return Ok(());
                }
                self.playback.phase = PlaybackPhase::Playing;
                self.publish_playback()
            }
            ClientCommand::Seek {
                expected_gen,
                position_sec,
            } => {
                if expected_gen != self.playback.gen
                    || !matches!(
                        self.playback.phase,
                        PlaybackPhase::Playing | PlaybackPhase::Paused
                    )
                {
                    return Ok(());
                }
                self.playback.position_sec = position_sec;
                self.publish_playback()
            }
            ClientCommand::AudioControl(audio_cmd) => self.handle_audio_control(audio_cmd),
            ClientCommand::HardwareKey(key) => {
                if key == KeyCode::Back && self.playback.phase != PlaybackPhase::Idle {
                    self.reset_to_idle();
                    return self.publish_playback();
                }
                self.publisher.publish(CoreEvent::HardwareKey(key))
            }
            ClientCommand::Resync { since_rev: _ } => Ok(()),
        }
    }

    /// Marks the currently resolving stream as ready if `gen` matches the active
    /// generation and phase is [`PlaybackPhase::Resolving`].
    pub fn on_stream_ready(&mut self, gen: PlaybackGen) -> Result<(), PortError> {
        if self.playback.phase != PlaybackPhase::Resolving || self.playback.gen != gen {
            return Ok(());
        }
        self.playback.phase = PlaybackPhase::Playing;
        self.publish_playback()
    }

    fn handle_audio_control(&mut self, cmd: AudioControlCmd) -> Result<(), PortError> {
        match cmd {
            AudioControlCmd::SetVolume { level_pct } => {
                self.audio.volume_pct = level_pct.min(100);
            }
            AudioControlCmd::SetMute { muted } => {
                self.audio.muted = muted;
            }
            AudioControlCmd::SelectDevice { device_id } => {
                self.audio.active_route.device_id = device_id;
            }
        }
        self.publish_audio()
    }

    fn reset_to_idle(&mut self) {
        self.playback.phase = PlaybackPhase::Idle;
        self.playback.media_id = None;
        self.playback.position_sec = 0;
    }

    fn next_state_rev(&self) -> u64 {
        self.state_rev.saturating_add(1)
    }

    fn publish_playback(&mut self) -> Result<(), PortError> {
        let next_rev = self.next_state_rev();
        self.publisher.publish(CoreEvent::PlaybackState {
            state_rev: next_rev,
            snapshot: self.playback.clone(),
        })?;
        self.state_rev = next_rev;
        Ok(())
    }

    fn publish_audio(&mut self) -> Result<(), PortError> {
        let next_rev = self.next_state_rev();
        self.publisher.publish(CoreEvent::AudioState {
            state_rev: next_rev,
            snapshot: self.audio.clone(),
        })?;
        self.state_rev = next_rev;
        Ok(())
    }
}

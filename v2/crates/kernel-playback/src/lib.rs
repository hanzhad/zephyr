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
                let mut next = self.playback.clone();
                next.phase = PlaybackPhase::Resolving;
                next.gen = gen;
                next.media_id = Some(media_id);
                next.position_sec = 0;
                self.publish_playback(next)
            }
            ClientCommand::Stop { expected_gen } => {
                if expected_gen != self.playback.gen || self.playback.phase == PlaybackPhase::Idle {
                    return Ok(());
                }
                let next = self.idle_snapshot();
                self.publish_playback(next)
            }
            ClientCommand::Pause { expected_gen } => {
                if expected_gen != self.playback.gen
                    || self.playback.phase != PlaybackPhase::Playing
                {
                    return Ok(());
                }
                let mut next = self.playback.clone();
                next.phase = PlaybackPhase::Paused;
                self.publish_playback(next)
            }
            ClientCommand::Resume { expected_gen } => {
                if expected_gen != self.playback.gen || self.playback.phase != PlaybackPhase::Paused
                {
                    return Ok(());
                }
                let mut next = self.playback.clone();
                next.phase = PlaybackPhase::Playing;
                self.publish_playback(next)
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
                let mut next = self.playback.clone();
                next.position_sec = position_sec;
                self.publish_playback(next)
            }
            ClientCommand::AudioControl(audio_cmd) => self.handle_audio_control(audio_cmd),
            ClientCommand::HardwareKey(key) => {
                if key == KeyCode::Back && self.playback.phase != PlaybackPhase::Idle {
                    let next = self.idle_snapshot();
                    return self.publish_playback(next);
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
        let mut next = self.playback.clone();
        next.phase = PlaybackPhase::Playing;
        self.publish_playback(next)
    }

    fn handle_audio_control(&mut self, cmd: AudioControlCmd) -> Result<(), PortError> {
        let mut next = self.audio.clone();
        match cmd {
            AudioControlCmd::SetVolume { level_pct } => {
                next.volume_pct = level_pct.min(100);
            }
            AudioControlCmd::SetMute { muted } => {
                next.muted = muted;
            }
            AudioControlCmd::SelectDevice { device_id } => {
                next.active_route.device_id = device_id;
            }
        }
        self.publish_audio(next)
    }

    fn idle_snapshot(&self) -> PlaybackSnapshot {
        let mut next = self.playback.clone();
        next.phase = PlaybackPhase::Idle;
        next.media_id = None;
        next.position_sec = 0;
        next
    }

    fn next_state_rev(&self) -> u64 {
        self.state_rev.saturating_add(1)
    }

    fn publish_playback(&mut self, next: PlaybackSnapshot) -> Result<(), PortError> {
        let next_rev = self.next_state_rev();
        self.publisher.publish(CoreEvent::PlaybackState {
            state_rev: next_rev,
            snapshot: next.clone(),
        })?;
        self.playback = next;
        self.state_rev = next_rev;
        Ok(())
    }

    fn publish_audio(&mut self, next: AudioSnapshot) -> Result<(), PortError> {
        let next_rev = self.next_state_rev();
        self.publisher.publish(CoreEvent::AudioState {
            state_rev: next_rev,
            snapshot: next.clone(),
        })?;
        self.audio = next;
        self.state_rev = next_rev;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_ports::fake::RecordingEventPublisher;

    #[test]
    fn failed_publish_full_leaves_state_unchanged_and_retry_succeeds() {
        let publisher = RecordingEventPublisher::with_capacity(1);
        let mut svc = PlaybackService::new(publisher.clone());

        // Succeeds and fills the single-event buffer (state_rev = 1).
        svc.handle_command(ClientCommand::Play {
            media_id: "movie-1".to_string(),
            gen: PlaybackGen(1),
        })
        .unwrap();
        assert_eq!(svc.state_rev, 1);

        // Fails with Full; phase, gen, media_id, position_sec, and state_rev stay intact.
        let err = svc.on_stream_ready(PlaybackGen(1)).unwrap_err();
        assert_eq!(err, PortError::Full);
        assert_eq!(svc.snapshot().phase, PlaybackPhase::Resolving);
        assert_eq!(svc.snapshot().gen, PlaybackGen(1));
        assert_eq!(svc.snapshot().media_id.as_deref(), Some("movie-1"));
        assert_eq!(svc.snapshot().position_sec, 0);
        assert_eq!(svc.state_rev, 1);

        // Recovery: retry the same PlaybackGen succeeds.
        publisher.clear();
        svc.on_stream_ready(PlaybackGen(1)).unwrap();
        assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);
        assert_eq!(svc.state_rev, 2);

        // Next Play with gen 2 fails when full, then retry with the same gen 2 succeeds.
        let err = svc
            .handle_command(ClientCommand::Play {
                media_id: "movie-2".to_string(),
                gen: PlaybackGen(2),
            })
            .unwrap_err();
        assert_eq!(err, PortError::Full);
        assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);
        assert_eq!(svc.snapshot().gen, PlaybackGen(1));
        assert_eq!(svc.snapshot().media_id.as_deref(), Some("movie-1"));
        assert_eq!(svc.state_rev, 2);

        publisher.clear();
        svc.handle_command(ClientCommand::Play {
            media_id: "movie-2".to_string(),
            gen: PlaybackGen(2),
        })
        .unwrap();
        assert_eq!(svc.snapshot().phase, PlaybackPhase::Resolving);
        assert_eq!(svc.snapshot().gen, PlaybackGen(2));
        assert_eq!(svc.snapshot().media_id.as_deref(), Some("movie-2"));
        assert_eq!(svc.state_rev, 3);
    }

    #[test]
    fn failed_publish_closed_leaves_playback_audio_and_rev_unchanged() {
        let publisher = RecordingEventPublisher::new();
        let mut svc = PlaybackService::new(publisher.clone());

        svc.handle_command(ClientCommand::Play {
            media_id: "movie-1".to_string(),
            gen: PlaybackGen(1),
        })
        .unwrap();
        svc.on_stream_ready(PlaybackGen(1)).unwrap();
        assert_eq!(svc.state_rev, 2);

        publisher.close();

        assert_eq!(
            svc.handle_command(ClientCommand::Pause {
                expected_gen: PlaybackGen(1),
            }),
            Err(PortError::Closed)
        );
        assert_eq!(
            svc.handle_command(ClientCommand::Seek {
                expected_gen: PlaybackGen(1),
                position_sec: 42,
            }),
            Err(PortError::Closed)
        );
        assert_eq!(
            svc.handle_command(ClientCommand::Stop {
                expected_gen: PlaybackGen(1),
            }),
            Err(PortError::Closed)
        );
        assert_eq!(
            svc.handle_command(ClientCommand::HardwareKey(KeyCode::Back)),
            Err(PortError::Closed)
        );
        assert_eq!(
            svc.handle_command(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
                level_pct: 35,
            })),
            Err(PortError::Closed)
        );
        assert_eq!(
            svc.handle_command(ClientCommand::AudioControl(AudioControlCmd::SetMute {
                muted: true,
            })),
            Err(PortError::Closed)
        );
        assert_eq!(
            svc.handle_command(ClientCommand::AudioControl(
                AudioControlCmd::SelectDevice {
                    device_id: DeviceId("hdmi-1".to_string()),
                },
            )),
            Err(PortError::Closed)
        );

        assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);
        assert_eq!(svc.snapshot().gen, PlaybackGen(1));
        assert_eq!(svc.snapshot().media_id.as_deref(), Some("movie-1"));
        assert_eq!(svc.snapshot().position_sec, 0);
        assert_eq!(svc.audio_snapshot().volume_pct, 100);
        assert!(!svc.audio_snapshot().muted);
        assert_eq!(svc.audio_snapshot().active_route.device_id.0, "default");
        assert_eq!(svc.state_rev, 2);
    }

    #[test]
    fn failed_publish_full_on_resume_and_audio_preserves_state_and_rev() {
        let publisher = RecordingEventPublisher::with_capacity(1);
        let mut svc = PlaybackService::new(publisher.clone());

        svc.handle_command(ClientCommand::Play {
            media_id: "movie-1".to_string(),
            gen: PlaybackGen(1),
        })
        .unwrap();
        publisher.clear();
        svc.on_stream_ready(PlaybackGen(1)).unwrap();
        publisher.clear();
        svc.handle_command(ClientCommand::Pause {
            expected_gen: PlaybackGen(1),
        })
        .unwrap();
        assert_eq!(svc.state_rev, 3);

        assert_eq!(
            svc.handle_command(ClientCommand::Resume {
                expected_gen: PlaybackGen(1),
            }),
            Err(PortError::Full)
        );
        assert_eq!(
            svc.handle_command(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
                level_pct: 55,
            })),
            Err(PortError::Full)
        );
        assert_eq!(svc.snapshot().phase, PlaybackPhase::Paused);
        assert_eq!(svc.audio_snapshot().volume_pct, 100);
        assert_eq!(svc.state_rev, 3);

        publisher.clear();
        svc.handle_command(ClientCommand::Resume {
            expected_gen: PlaybackGen(1),
        })
        .unwrap();
        assert_eq!(svc.snapshot().phase, PlaybackPhase::Playing);
        assert_eq!(svc.state_rev, 4);
    }
}

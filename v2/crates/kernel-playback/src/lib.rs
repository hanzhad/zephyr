//! Pure playback and audio orchestration state machine over [`EventPublisher`].
//!
//! Enforces monotonic [`PlaybackGen`] fencing for playback lifecycle commands
//! and late stream-ready/buffering/failure notifications, leaves
//! [`AudioControlCmd`] gen-exempt, emits [`PlaybackEffect`] descriptors for
//! runtime execution, and resets active playback to `Idle` on `KeyCode::Back`
//! (`HA-01`).

use std::collections::VecDeque;

use contracts::common::{DeviceId, KeyCode, PlaybackGen};
use contracts::kernel::{
    AudioControlCmd, AudioSnapshot, ClientCommand, CoreEvent, PlaybackPhase, PlaybackSnapshot,
    ToastKind,
};
use contracts::os::{AudioOutputKind, AudioRoute};
use kernel_ports::{EventPublisher, PortError};

/// Side-effect descriptors emitted by [`PlaybackService`] for the runtime to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackEffect {
    ResolveAndPlay {
        media_id: String,
        gen: PlaybackGen,
    },
    CancelResolve {
        gen: PlaybackGen,
    },
    StopPlayback {
        gen: PlaybackGen,
        immediate_ui_only: bool,
    },
    PausePlayback {
        gen: PlaybackGen,
    },
    ResumePlayback {
        gen: PlaybackGen,
    },
    SeekPlayback {
        gen: PlaybackGen,
        position_sec: u64,
    },
}

/// Maximum number of undrained [`PlaybackEffect`] descriptors retained by
/// [`PlaybackService`] before the oldest queued effect is dropped.
///
/// In runtime wiring (`KA-2`), `EffectExecutor` drains this queue via
/// `KernelRouter::drain_effects()`.
pub const MAX_PENDING_EFFECTS: usize = 256;

/// Pure orchestration service managing playback lifecycle and audio mixer state.
pub struct PlaybackService<P: EventPublisher> {
    publisher: P,
    playback: PlaybackSnapshot,
    audio: AudioSnapshot,
    state_rev: u64,
    effects: VecDeque<PlaybackEffect>,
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
            effects: VecDeque::new(),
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

    /// Returns the current monotonic state revision.
    pub fn state_rev(&self) -> u64 {
        self.state_rev
    }

    /// Drains pending [`PlaybackEffect`] descriptors produced by state transitions.
    ///
    /// In runtime wiring (`KA-2`), `EffectExecutor` drains this queue via
    /// `KernelRouter::drain_effects()`. While undrained, entries are capped at
    /// [`MAX_PENDING_EFFECTS`], dropping the oldest effect when full.
    pub fn drain_effects(&mut self) -> Vec<PlaybackEffect> {
        std::mem::take(&mut self.effects).into()
    }

    /// Handles a single [`ClientCommand`], publishing resulting events with
    /// strictly increasing `state_rev` values.
    pub fn handle_command(&mut self, cmd: ClientCommand) -> Result<(), PortError> {
        match cmd {
            ClientCommand::Play { media_id, gen } => {
                if gen <= self.playback.gen {
                    return Ok(());
                }
                let mut effects = Vec::new();
                if self.playback.phase == PlaybackPhase::Resolving {
                    effects.push(PlaybackEffect::CancelResolve {
                        gen: self.playback.gen,
                    });
                }
                effects.push(PlaybackEffect::ResolveAndPlay {
                    media_id: media_id.clone(),
                    gen,
                });
                let mut next = self.playback.clone();
                next.phase = PlaybackPhase::Resolving;
                next.gen = gen;
                next.media_id = Some(media_id);
                next.position_sec = 0;
                self.publish_playback_with_effects(next, effects)
            }
            ClientCommand::Stop { expected_gen } => {
                if expected_gen != self.playback.gen || self.playback.phase == PlaybackPhase::Idle {
                    return Ok(());
                }
                let mut effects = Vec::new();
                if self.playback.phase == PlaybackPhase::Resolving {
                    effects.push(PlaybackEffect::CancelResolve { gen: expected_gen });
                }
                effects.push(PlaybackEffect::StopPlayback {
                    gen: expected_gen,
                    immediate_ui_only: false,
                });
                let next = self.idle_snapshot();
                self.publish_playback_with_effects(next, effects)
            }
            ClientCommand::Pause { expected_gen } => {
                if expected_gen != self.playback.gen
                    || self.playback.phase != PlaybackPhase::Playing
                {
                    return Ok(());
                }
                let mut next = self.playback.clone();
                next.phase = PlaybackPhase::Paused;
                self.publish_playback_with_effects(
                    next,
                    vec![PlaybackEffect::PausePlayback { gen: expected_gen }],
                )
            }
            ClientCommand::Resume { expected_gen } => {
                if expected_gen != self.playback.gen || self.playback.phase != PlaybackPhase::Paused
                {
                    return Ok(());
                }
                let mut next = self.playback.clone();
                next.phase = PlaybackPhase::Playing;
                self.publish_playback_with_effects(
                    next,
                    vec![PlaybackEffect::ResumePlayback { gen: expected_gen }],
                )
            }
            ClientCommand::Seek {
                expected_gen,
                position_sec,
            } => {
                if expected_gen != self.playback.gen
                    || !matches!(
                        self.playback.phase,
                        PlaybackPhase::Playing | PlaybackPhase::Paused | PlaybackPhase::Buffering
                    )
                {
                    return Ok(());
                }
                let mut next = self.playback.clone();
                next.position_sec = position_sec;
                self.publish_playback_with_effects(
                    next,
                    vec![PlaybackEffect::SeekPlayback {
                        gen: expected_gen,
                        position_sec,
                    }],
                )
            }
            ClientCommand::AudioControl(audio_cmd) => self.handle_audio_control(audio_cmd),
            ClientCommand::HardwareKey(key) => {
                if key == KeyCode::Back && self.playback.phase != PlaybackPhase::Idle {
                    let prev_gen = self.playback.gen;
                    let mut effects = Vec::new();
                    if self.playback.phase == PlaybackPhase::Resolving {
                        effects.push(PlaybackEffect::CancelResolve { gen: prev_gen });
                    }
                    effects.push(PlaybackEffect::StopPlayback {
                        gen: prev_gen,
                        immediate_ui_only: true,
                    });
                    let next = self.idle_snapshot();
                    return self.publish_playback_with_effects(next, effects);
                }
                self.publisher.publish(CoreEvent::HardwareKey(key))
            }
            ClientCommand::Resync { since_rev: _ } => {
                self.publisher.publish(CoreEvent::PlaybackState {
                    state_rev: self.state_rev,
                    snapshot: self.playback.clone(),
                })?;
                self.publisher.publish(CoreEvent::AudioState {
                    state_rev: self.state_rev,
                    snapshot: self.audio.clone(),
                })
            }
        }
    }

    /// Marks the currently resolving or buffering stream as ready if `gen`
    /// matches the active generation.
    pub fn on_stream_ready(&mut self, gen: PlaybackGen) -> Result<(), PortError> {
        if self.playback.gen != gen
            || !matches!(
                self.playback.phase,
                PlaybackPhase::Resolving | PlaybackPhase::Buffering
            )
        {
            return Ok(());
        }
        let mut next = self.playback.clone();
        next.phase = PlaybackPhase::Playing;
        self.publish_playback(next)
    }

    /// Marks the active stream as buffering if `gen` matches the active
    /// generation and phase is [`PlaybackPhase::Resolving`] or
    /// [`PlaybackPhase::Playing`].
    pub fn on_buffering(&mut self, gen: PlaybackGen) -> Result<(), PortError> {
        if self.playback.gen != gen
            || !matches!(
                self.playback.phase,
                PlaybackPhase::Resolving | PlaybackPhase::Playing
            )
        {
            return Ok(());
        }
        let mut next = self.playback.clone();
        next.phase = PlaybackPhase::Buffering;
        self.publish_playback(next)
    }

    /// Handles a stream failure notification with generation fencing.
    ///
    /// Stale generations or failures while already `Idle` are dropped silently.
    /// Current-generation failures transition playback to `Idle` and emit an
    /// error [`CoreEvent::Toast`].
    pub fn on_stream_failed(&mut self, gen: PlaybackGen, error: String) -> Result<(), PortError> {
        if self.playback.gen != gen || self.playback.phase == PlaybackPhase::Idle {
            return Ok(());
        }
        let effects = match self.playback.phase {
            PlaybackPhase::Resolving => vec![PlaybackEffect::CancelResolve { gen }],
            PlaybackPhase::Buffering | PlaybackPhase::Playing | PlaybackPhase::Paused => {
                vec![PlaybackEffect::StopPlayback {
                    gen,
                    immediate_ui_only: true,
                }]
            }
            PlaybackPhase::Idle | PlaybackPhase::Error => Vec::new(),
        };
        let next = self.idle_snapshot();
        self.publish_playback_with_effects(next, effects)?;
        self.publisher.publish(CoreEvent::Toast {
            kind: ToastKind::Error,
            message: error,
        })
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
        self.publish_playback_with_effects(next, Vec::new())
    }

    fn publish_playback_with_effects(
        &mut self,
        next: PlaybackSnapshot,
        effects: Vec<PlaybackEffect>,
    ) -> Result<(), PortError> {
        let next_rev = self.next_state_rev();
        self.publisher.publish(CoreEvent::PlaybackState {
            state_rev: next_rev,
            snapshot: next.clone(),
        })?;
        self.playback = next;
        self.state_rev = next_rev;
        for effect in effects {
            self.push_effect(effect);
        }
        Ok(())
    }

    /// Appends a [`PlaybackEffect`] while bounding the queue to [`MAX_PENDING_EFFECTS`].
    ///
    /// Drops the oldest queued effect when full so memory remains strictly bounded
    /// even before `EffectExecutor` (`KA-2`) drains it via `KernelRouter::drain_effects()`.
    fn push_effect(&mut self, effect: PlaybackEffect) {
        if self.effects.len() == MAX_PENDING_EFFECTS {
            self.effects.pop_front();
        }
        self.effects.push_back(effect);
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

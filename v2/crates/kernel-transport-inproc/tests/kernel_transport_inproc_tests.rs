//! Acceptance tests for `kernel-transport-inproc` (`InProcTransport`).
//!
//! Covers:
//! - `KernelProtocol::v1()` reporting and command/response round-trip over
//!   in-process channels with zero network I/O.
//! - FIFO event subscription ordering across single, multiple, and late
//!   subscribers.
//! - Closed-channel error handling (`PortError::Closed`) for commands and
//!   event subscriptions, plus isolation when an individual subscriber drops.
//! - Clean, idempotent offline shutdown without panics or hangs.
//!
//! Expected `InProcTransport` API surface:
//! - `InProcTransport::new() -> Self`
//! - `protocol(&self) -> KernelProtocol`
//! - `command_sink(&self) -> impl CommandSink + Clone`
//! - `event_publisher(&self) -> impl EventPublisher + Clone`
//! - `recv_command(&self) -> Result<ClientCommand, PortError>`
//! - `subscribe(&self) -> <Subscriber>` with `recv(&self) -> Result<CoreEvent, PortError>`
//! - `shutdown(&self)`

use std::sync::Arc;
use std::thread;

use contracts::common::{DeviceId, KeyCode, PlaybackGen};
use contracts::kernel::{
    AudioControlCmd, AudioSnapshot, ClientCommand, CoreEvent, KernelProtocol, PlaybackPhase,
    PlaybackSnapshot, ToastKind, KERNEL_PROTOCOL_VERSION,
};
use contracts::os::{AudioOutputKind, AudioRoute};
use kernel_ports::{CommandSink, EventPublisher, PortError};
use kernel_transport_inproc::InProcTransport;

fn sample_audio_snapshot(volume_pct: u8, muted: bool) -> AudioSnapshot {
    AudioSnapshot {
        volume_pct,
        muted,
        active_route: AudioRoute {
            kind: AudioOutputKind::Hdmi,
            device_id: DeviceId("hdmi-0".to_string()),
            label: "HDMI Output".to_string(),
        },
        is_fallback: false,
    }
}

fn sample_playback_snapshot(
    phase: PlaybackPhase,
    gen: u64,
    media_id: Option<&str>,
    position_sec: u64,
) -> PlaybackSnapshot {
    PlaybackSnapshot {
        phase,
        gen: PlaybackGen(gen),
        media_id: media_id.map(str::to_string),
        position_sec,
    }
}

#[test]
fn reports_kernel_protocol_v1() {
    let transport = InProcTransport::new();
    assert_eq!(transport.protocol(), KernelProtocol::v1());
    assert_eq!(transport.protocol().version, KERNEL_PROTOCOL_VERSION);
}

#[test]
fn command_and_event_round_trip_preserves_variants_and_order() {
    let transport = InProcTransport::new();
    let cmd_sink = transport.command_sink();
    let event_pub = transport.event_publisher();
    let sub = transport.subscribe();

    let commands = vec![
        ClientCommand::Play {
            media_id: "movie-42".to_string(),
            gen: PlaybackGen(1),
        },
        ClientCommand::Pause {
            expected_gen: PlaybackGen(1),
        },
        ClientCommand::Resume {
            expected_gen: PlaybackGen(1),
        },
        ClientCommand::Seek {
            expected_gen: PlaybackGen(1),
            position_sec: 120,
        },
        ClientCommand::AudioControl(AudioControlCmd::SetVolume { level_pct: 65 }),
        ClientCommand::AudioControl(AudioControlCmd::SetMute { muted: true }),
        ClientCommand::AudioControl(AudioControlCmd::SelectDevice {
            device_id: DeviceId("jack-0".to_string()),
        }),
        ClientCommand::Resync { since_rev: 3 },
        ClientCommand::HardwareKey(KeyCode::PlayPause),
        ClientCommand::Stop {
            expected_gen: PlaybackGen(1),
        },
    ];

    for cmd in &commands {
        cmd_sink
            .send_command(cmd.clone())
            .expect("sending command on open transport must succeed");
    }

    for expected_cmd in &commands {
        let received = transport
            .recv_command()
            .expect("receiving queued command must succeed");
        assert_eq!(&received, expected_cmd);

        let response = match received {
            ClientCommand::Play { media_id, gen } => CoreEvent::PlaybackState {
                state_rev: 1,
                snapshot: sample_playback_snapshot(
                    PlaybackPhase::Playing,
                    gen.0,
                    Some(&media_id),
                    0,
                ),
            },
            ClientCommand::Pause { expected_gen } => CoreEvent::PlaybackState {
                state_rev: 2,
                snapshot: sample_playback_snapshot(
                    PlaybackPhase::Paused,
                    expected_gen.0,
                    Some("movie-42"),
                    0,
                ),
            },
            ClientCommand::Resume { expected_gen } => CoreEvent::PlaybackState {
                state_rev: 3,
                snapshot: sample_playback_snapshot(
                    PlaybackPhase::Playing,
                    expected_gen.0,
                    Some("movie-42"),
                    0,
                ),
            },
            ClientCommand::Seek {
                expected_gen,
                position_sec,
            } => CoreEvent::PlaybackState {
                state_rev: 4,
                snapshot: sample_playback_snapshot(
                    PlaybackPhase::Playing,
                    expected_gen.0,
                    Some("movie-42"),
                    position_sec,
                ),
            },
            ClientCommand::AudioControl(AudioControlCmd::SetVolume { level_pct }) => {
                CoreEvent::AudioState {
                    state_rev: 5,
                    snapshot: sample_audio_snapshot(level_pct, false),
                }
            }
            ClientCommand::AudioControl(AudioControlCmd::SetMute { muted }) => {
                CoreEvent::AudioState {
                    state_rev: 6,
                    snapshot: sample_audio_snapshot(65, muted),
                }
            }
            ClientCommand::AudioControl(AudioControlCmd::SelectDevice { .. }) => CoreEvent::Toast {
                kind: ToastKind::Info,
                message: "device selected".to_string(),
            },
            ClientCommand::Resync { since_rev } => CoreEvent::Toast {
                kind: ToastKind::Info,
                message: format!("resync:{since_rev}"),
            },
            ClientCommand::HardwareKey(key) => CoreEvent::HardwareKey(key),
            ClientCommand::Stop { expected_gen } => CoreEvent::PlaybackState {
                state_rev: 7,
                snapshot: sample_playback_snapshot(PlaybackPhase::Idle, expected_gen.0, None, 0),
            },
        };

        event_pub
            .publish(response.clone())
            .expect("publishing response event must succeed");
        let observed = sub.recv().expect("subscriber must receive published event");
        assert_eq!(observed, response);
    }
}

#[test]
fn event_subscriptions_preserve_fifo_ordering_across_multiple_subscribers() {
    let transport = InProcTransport::new();
    let event_pub = transport.event_publisher();
    let sub_a = transport.subscribe();
    let sub_b = transport.subscribe();

    let first_wave = vec![
        CoreEvent::PlaybackState {
            state_rev: 1,
            snapshot: sample_playback_snapshot(PlaybackPhase::Resolving, 1, Some("ep-1"), 0),
        },
        CoreEvent::PlaybackState {
            state_rev: 2,
            snapshot: sample_playback_snapshot(PlaybackPhase::Playing, 1, Some("ep-1"), 10),
        },
        CoreEvent::AudioState {
            state_rev: 3,
            snapshot: sample_audio_snapshot(50, false),
        },
    ];

    for event in &first_wave {
        event_pub
            .publish(event.clone())
            .expect("publishing first wave must succeed");
    }

    let late_sub = transport.subscribe();

    let second_wave = vec![
        CoreEvent::Toast {
            kind: ToastKind::Warning,
            message: "buffering".to_string(),
        },
        CoreEvent::HardwareKey(KeyCode::VolumeUp),
    ];

    for event in &second_wave {
        event_pub
            .publish(event.clone())
            .expect("publishing second wave must succeed");
    }

    let expected_full: Vec<CoreEvent> = first_wave
        .iter()
        .chain(second_wave.iter())
        .cloned()
        .collect();

    for expected in &expected_full {
        assert_eq!(sub_a.recv().expect("sub_a event"), *expected);
        assert_eq!(sub_b.recv().expect("sub_b event"), *expected);
    }

    for expected in &second_wave {
        assert_eq!(late_sub.recv().expect("late_sub event"), *expected);
    }
}

#[test]
fn dropping_one_subscriber_does_not_affect_remaining_subscribers() {
    let transport = InProcTransport::new();
    let event_pub = transport.event_publisher();
    let dropped_sub = transport.subscribe();
    let active_sub = transport.subscribe();

    drop(dropped_sub);

    let event = CoreEvent::Toast {
        kind: ToastKind::Info,
        message: "still alive".to_string(),
    };
    event_pub
        .publish(event.clone())
        .expect("publish must succeed with remaining active subscriber");
    assert_eq!(
        active_sub.recv().expect("active subscriber receives event"),
        event
    );
}

#[test]
fn shutdown_returns_closed_errors_for_commands_and_events() {
    let transport = InProcTransport::new();
    let cmd_sink = transport.command_sink();
    let event_pub = transport.event_publisher();
    let sub = transport.subscribe();

    transport.shutdown();

    assert_eq!(
        cmd_sink.send_command(ClientCommand::Stop {
            expected_gen: PlaybackGen(0),
        }),
        Err(PortError::Closed)
    );
    assert_eq!(
        event_pub.publish(CoreEvent::Toast {
            kind: ToastKind::Error,
            message: "after shutdown".to_string(),
        }),
        Err(PortError::Closed)
    );
    assert_eq!(transport.recv_command(), Err(PortError::Closed));
    assert_eq!(sub.recv(), Err(PortError::Closed));
}

#[test]
fn shutdown_is_idempotent_and_unblocks_cross_thread_round_trip() {
    let transport = Arc::new(InProcTransport::new());
    let cmd_sink = transport.command_sink();
    let event_pub = transport.event_publisher();
    let sub = transport.subscribe();

    let server_transport = Arc::clone(&transport);
    let server = thread::spawn(move || {
        while let Ok(cmd) = server_transport.recv_command() {
            if let ClientCommand::Play { media_id, gen } = cmd {
                let _ = event_pub.publish(CoreEvent::PlaybackState {
                    state_rev: 1,
                    snapshot: sample_playback_snapshot(
                        PlaybackPhase::Playing,
                        gen.0,
                        Some(&media_id),
                        0,
                    ),
                });
            }
        }
    });

    cmd_sink
        .send_command(ClientCommand::Play {
            media_id: "cross-thread-1".to_string(),
            gen: PlaybackGen(7),
        })
        .expect("cross-thread command send must succeed");

    let event = sub
        .recv()
        .expect("cross-thread event receive must succeed");
    assert_eq!(
        event,
        CoreEvent::PlaybackState {
            state_rev: 1,
            snapshot: sample_playback_snapshot(
                PlaybackPhase::Playing,
                7,
                Some("cross-thread-1"),
                0,
            ),
        }
    );

    transport.shutdown();
    transport.shutdown();

    server.join().expect("server thread must exit cleanly after shutdown");
    assert_eq!(sub.recv(), Err(PortError::Closed));
}

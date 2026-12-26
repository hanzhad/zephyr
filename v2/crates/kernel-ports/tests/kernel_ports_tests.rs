//! Acceptance tests for `kernel-ports` (Wave 1A).
//!
//! Pure kernel-internal port contracts with zero I/O, OS, DB, HTTP, or async
//! runtime dependencies.
//!
//! Expected `v2/crates/kernel-ports/Cargo.toml` dependencies:
//! ```toml
//! [dependencies]
//! contracts = { path = "../contracts" }
//! ```
//!
//! Expected public API in `kernel_ports`:
//!
//! - `#[derive(Clone, Debug, PartialEq, Eq)]` (implements `std::fmt::Display` + `std::error::Error`)
//!   ```rust
//!   pub enum PortError {
//!       Closed,
//!       Full,
//!       Rejected { reason: String },
//!   }
//!   ```
//!
//! - `pub trait ClockPort: Send + Sync`:
//!   - `fn now_ms(&self) -> u64;`
//!   - `fn monotonic_ms(&self) -> u64;`
//!
//! - `pub trait RngPort: Send + Sync`:
//!   - `fn next_u64(&self) -> u64;`
//!
//! - `pub trait CommandSink: Send + Sync`:
//!   - `fn send_command(&self, cmd: contracts::kernel::ClientCommand) -> Result<(), PortError>;`
//!
//! - `pub trait EventPublisher: Send + Sync`:
//!   - `fn publish(&self, event: contracts::kernel::CoreEvent) -> Result<(), PortError>;`
//!
//! - `pub mod fake` (deterministic in-memory fakes for tests, zero I/O):
//!   - `pub struct FakeClock` (implements `ClockPort`, `Clone`, `Default`):
//!     - `FakeClock::new(wall_ms: u64, monotonic_ms: u64) -> Self`
//!     - `FakeClock::advance_ms(&self, delta_ms: u64)` (advances both wall and monotonic clocks)
//!     - `FakeClock::set_wall_ms(&self, wall_ms: u64)` (updates wall clock only)
//!   - `pub struct FakeRng` (implements `RngPort`, `Clone`):
//!     - `FakeRng::from_sequence(values: impl IntoIterator<Item = u64>) -> Self`
//!     - `FakeRng::new_seeded(seed: u64) -> Self`
//!   - `pub struct RecordingEventPublisher` (implements `EventPublisher`, `Clone`, `Default`):
//!     - `RecordingEventPublisher::new() -> Self`
//!     - `RecordingEventPublisher::with_capacity(max_events: usize) -> Self`
//!     - `RecordingEventPublisher::close(&self)`
//!     - `RecordingEventPublisher::events(&self) -> Vec<contracts::kernel::CoreEvent>`
//!     - `RecordingEventPublisher::clear(&self)`

use std::sync::{Arc, Mutex};

use contracts::common::{DeviceId, KeyCode, PlaybackGen};
use contracts::kernel::{
    AudioControlCmd, AudioSnapshot, ClientCommand, CoreEvent, PlaybackPhase, PlaybackSnapshot,
    ToastKind,
};
use contracts::os::{AudioOutputKind, AudioRoute};
use kernel_ports::fake::{FakeClock, FakeRng, RecordingEventPublisher};
use kernel_ports::{ClockPort, CommandSink, EventPublisher, PortError, RngPort};

fn assert_object_safe_and_send_sync(
    _clock: Arc<dyn ClockPort>,
    _rng: Arc<dyn RngPort>,
    _sink: Arc<dyn CommandSink>,
    _pub_: Arc<dyn EventPublisher>,
) {
}

#[derive(Default)]
struct RecordingCommandSink {
    commands: Mutex<Vec<ClientCommand>>,
    closed: Mutex<bool>,
}

impl RecordingCommandSink {
    fn close(&self) {
        *self.closed.lock().expect("closed lock") = true;
    }

    fn take(&self) -> Vec<ClientCommand> {
        std::mem::take(&mut *self.commands.lock().expect("commands lock"))
    }
}

impl CommandSink for RecordingCommandSink {
    fn send_command(&self, cmd: ClientCommand) -> Result<(), PortError> {
        if *self.closed.lock().expect("closed lock") {
            return Err(PortError::Closed);
        }
        if matches!(cmd, ClientCommand::Play { ref media_id, .. } if media_id.is_empty()) {
            return Err(PortError::Rejected {
                reason: "empty media_id".to_string(),
            });
        }
        self.commands.lock().expect("commands lock").push(cmd);
        Ok(())
    }
}

fn sample_playback_event(state_rev: u64, phase: PlaybackPhase, gen: u64) -> CoreEvent {
    CoreEvent::PlaybackState {
        state_rev,
        snapshot: PlaybackSnapshot {
            phase,
            gen: PlaybackGen(gen),
            media_id: Some("movie-1".to_string()),
            position_sec: 42,
        },
    }
}

fn sample_audio_event(state_rev: u64) -> CoreEvent {
    CoreEvent::AudioState {
        state_rev,
        snapshot: AudioSnapshot {
            volume_pct: 65,
            muted: false,
            active_route: AudioRoute {
                kind: AudioOutputKind::Hdmi,
                device_id: DeviceId("hdmi-0".to_string()),
                label: "HDMI Out".to_string(),
            },
            is_fallback: false,
        },
    }
}

#[test]
fn traits_are_object_safe_and_send_sync() {
    let clock: Arc<dyn ClockPort> = Arc::new(FakeClock::new(1_000, 100));
    let rng: Arc<dyn RngPort> = Arc::new(FakeRng::new_seeded(42));
    let sink: Arc<dyn CommandSink> = Arc::new(RecordingCommandSink::default());
    let publisher: Arc<dyn EventPublisher> = Arc::new(RecordingEventPublisher::new());

    assert_object_safe_and_send_sync(clock, rng, sink, publisher);
}

#[test]
fn fake_clock_tracks_wall_and_monotonic_time_independently() {
    let clock = FakeClock::new(1_700_000_000_000, 500);
    assert_eq!(clock.now_ms(), 1_700_000_000_000);
    assert_eq!(clock.monotonic_ms(), 500);

    clock.advance_ms(250);
    assert_eq!(clock.now_ms(), 1_700_000_000_250);
    assert_eq!(clock.monotonic_ms(), 750);

    // Wall clock jump (e.g. NTP sync) must not move monotonic clock backwards.
    clock.set_wall_ms(1_600_000_000_000);
    assert_eq!(clock.now_ms(), 1_600_000_000_000);
    assert_eq!(clock.monotonic_ms(), 750);

    let shared: Arc<dyn ClockPort> = Arc::new(clock.clone());
    clock.advance_ms(50);
    assert_eq!(shared.now_ms(), 1_600_000_000_050);
    assert_eq!(shared.monotonic_ms(), 800);
}

#[test]
fn fake_rng_replays_sequence_in_order() {
    let rng = FakeRng::from_sequence([10_u64, 20, 30, 40]);
    assert_eq!(rng.next_u64(), 10);
    assert_eq!(rng.next_u64(), 20);
    assert_eq!(rng.next_u64(), 30);
    assert_eq!(rng.next_u64(), 40);
}

#[test]
fn fake_rng_seeded_is_deterministic_per_seed() {
    let a = FakeRng::new_seeded(12345);
    let b = FakeRng::new_seeded(12345);
    let c = FakeRng::new_seeded(99999);

    let seq_a: Vec<u64> = (0..8).map(|_| a.next_u64()).collect();
    let seq_b: Vec<u64> = (0..8).map(|_| b.next_u64()).collect();
    let seq_c: Vec<u64> = (0..8).map(|_| c.next_u64()).collect();

    assert_eq!(seq_a, seq_b);
    assert_ne!(seq_a, seq_c);
}

#[test]
fn command_sink_forwards_commands_and_reports_errors() {
    let sink = RecordingCommandSink::default();

    sink.send_command(ClientCommand::Play {
        media_id: "ch-1".to_string(),
        gen: PlaybackGen(1),
    })
    .expect("valid play command");
    sink.send_command(ClientCommand::AudioControl(AudioControlCmd::SetVolume {
        level_pct: 55,
    }))
    .expect("audio control command");
    sink.send_command(ClientCommand::HardwareKey(KeyCode::Back))
        .expect("hardware key command");
    sink.send_command(ClientCommand::Resync { since_rev: 3 })
        .expect("resync command");

    assert_eq!(
        sink.send_command(ClientCommand::Play {
            media_id: String::new(),
            gen: PlaybackGen(2),
        }),
        Err(PortError::Rejected {
            reason: "empty media_id".to_string(),
        })
    );

    let recorded = sink.take();
    assert_eq!(recorded.len(), 4);
    assert_eq!(recorded[3], ClientCommand::Resync { since_rev: 3 });

    sink.close();
    assert_eq!(
        sink.send_command(ClientCommand::Stop {
            expected_gen: PlaybackGen(1),
        }),
        Err(PortError::Closed)
    );
}

#[test]
fn recording_event_publisher_records_clears_and_enforces_limits() {
    let publisher = RecordingEventPublisher::with_capacity(2);
    let e1 = sample_playback_event(1, PlaybackPhase::Playing, 1);
    let e2 = sample_audio_event(2);
    let e3 = CoreEvent::Toast {
        kind: ToastKind::Info,
        message: "overflow".to_string(),
    };

    publisher.publish(e1.clone()).expect("first event");
    publisher.publish(e2.clone()).expect("second event");
    assert_eq!(publisher.publish(e3.clone()), Err(PortError::Full));
    assert_eq!(publisher.events(), vec![e1, e2]);

    publisher.clear();
    assert!(publisher.events().is_empty());

    publisher.publish(e3.clone()).expect("event after clear");
    assert_eq!(publisher.events(), vec![e3]);

    publisher.close();
    assert_eq!(
        publisher.publish(CoreEvent::HardwareKey(KeyCode::Home)),
        Err(PortError::Closed)
    );
}

#[test]
fn port_error_implements_display_and_std_error() {
    let variants = [
        PortError::Closed,
        PortError::Full,
        PortError::Rejected {
            reason: "bad command".to_string(),
        },
    ];
    for err in variants {
        let std_err: &dyn std::error::Error = &err;
        assert!(!std_err.to_string().is_empty());
    }
}

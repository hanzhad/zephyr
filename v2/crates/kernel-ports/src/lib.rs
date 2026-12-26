//! Pure kernel-internal port contracts with zero I/O, OS, DB, HTTP, or async
//! runtime dependencies.

use std::fmt;

use contracts::kernel::{ClientCommand, CoreEvent};

/// Error returned by kernel port operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortError {
    /// The target port has been closed and no longer accepts messages.
    Closed,
    /// The target port buffer is at capacity.
    Full,
    /// The operation was rejected for the specified reason.
    Rejected { reason: String },
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("port closed"),
            Self::Full => f.write_str("port full"),
            Self::Rejected { reason } => write!(f, "port rejected: {reason}"),
        }
    }
}

impl std::error::Error for PortError {}

/// Port providing wall-clock and monotonic timestamps in milliseconds.
pub trait ClockPort: Send + Sync {
    /// Current wall-clock time in milliseconds since the Unix epoch.
    fn now_ms(&self) -> u64;

    /// Monotonic clock reading in milliseconds.
    fn monotonic_ms(&self) -> u64;
}

/// Port providing pseudo-random `u64` values.
pub trait RngPort: Send + Sync {
    /// Return the next pseudo-random `u64`.
    fn next_u64(&self) -> u64;
}

/// Sink accepting client commands destined for the kernel.
pub trait CommandSink: Send + Sync {
    /// Forward a single client command into the kernel.
    fn send_command(&self, cmd: ClientCommand) -> Result<(), PortError>;
}

/// Publisher emitting core events to subscribers.
pub trait EventPublisher: Send + Sync {
    /// Publish a single core event.
    fn publish(&self, event: CoreEvent) -> Result<(), PortError>;
}

/// Specification for starting media playback on the OS media backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaySpec {
    /// Monotonic playback generation fence.
    pub gen: u64,
    /// Resolved stream URL or local path.
    pub url: String,
    /// Optional initial seek position in seconds.
    pub start_position_sec: Option<u64>,
    /// Optional HTTP headers forwarded to the media engine.
    pub headers: Vec<(String, String)>,
}

/// Lifecycle and status events emitted by the OS media backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaEvent {
    /// Playback started or resumed for the given generation.
    Started { gen: u64 },
    /// Backend is buffering media data.
    Buffering { gen: u64 },
    /// Periodic position update in seconds.
    Position { gen: u64, position_sec: u64 },
    /// Playback paused for the given generation.
    Paused { gen: u64 },
    /// Stream reached end-of-file naturally.
    Eof { gen: u64 },
    /// Backend encountered a playback error.
    Error { gen: u64, message: String },
}

/// Pure port for issuing fenced media playback commands to the OS runtime.
pub trait OsCommandPort: Send + Sync {
    /// Starts playback for `spec`.
    fn play(&self, spec: PlaySpec) -> Result<(), PortError>;

    /// Stops playback if the active generation matches `expected_gen`.
    fn stop(&self, expected_gen: u64) -> Result<(), PortError>;

    /// Pauses playback if the active generation matches `expected_gen`.
    fn pause(&self, expected_gen: u64) -> Result<(), PortError>;

    /// Resumes playback if the active generation matches `expected_gen`.
    fn resume(&self, expected_gen: u64) -> Result<(), PortError>;

    /// Seeks to `position_sec` if the active generation matches `expected_gen`.
    fn seek(&self, expected_gen: u64, position_sec: u64) -> Result<(), PortError>;
}

/// Deterministic in-memory fakes for tests. Zero I/O.
pub mod fake {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, MutexGuard};

    use contracts::kernel::CoreEvent;

    use crate::{ClockPort, EventPublisher, PortError, RngPort};

    fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(|err| err.into_inner())
    }

    #[derive(Debug, Default)]
    struct ClockState {
        wall_ms: u64,
        monotonic_ms: u64,
    }

    /// Deterministic fake clock with independent wall and monotonic readings.
    ///
    /// Clones share the same underlying state.
    #[derive(Clone, Debug, Default)]
    pub struct FakeClock {
        inner: Arc<Mutex<ClockState>>,
    }

    impl FakeClock {
        /// Create a new `FakeClock` initialized with the given timestamps.
        pub fn new(wall_ms: u64, monotonic_ms: u64) -> Self {
            Self {
                inner: Arc::new(Mutex::new(ClockState {
                    wall_ms,
                    monotonic_ms,
                })),
            }
        }

        /// Advance both wall and monotonic clocks by `delta_ms`.
        pub fn advance_ms(&self, delta_ms: u64) {
            let mut state = lock_unpoisoned(&self.inner);
            state.wall_ms = state.wall_ms.saturating_add(delta_ms);
            state.monotonic_ms = state.monotonic_ms.saturating_add(delta_ms);
        }

        /// Update only the wall clock reading, leaving monotonic time unchanged.
        pub fn set_wall_ms(&self, wall_ms: u64) {
            let mut state = lock_unpoisoned(&self.inner);
            state.wall_ms = wall_ms;
        }
    }

    impl ClockPort for FakeClock {
        fn now_ms(&self) -> u64 {
            lock_unpoisoned(&self.inner).wall_ms
        }

        fn monotonic_ms(&self) -> u64 {
            lock_unpoisoned(&self.inner).monotonic_ms
        }
    }

    #[derive(Debug)]
    enum RngState {
        Sequence(VecDeque<u64>),
        Seeded(u64),
    }

    /// Deterministic fake RNG supporting scripted sequences or seeded PRNG output.
    ///
    /// Clones share the same underlying state.
    #[derive(Clone, Debug)]
    pub struct FakeRng {
        inner: Arc<Mutex<RngState>>,
    }

    impl FakeRng {
        /// Create a `FakeRng` that yields values from `values` in order.
        ///
        /// Returns `0` once the sequence is exhausted.
        pub fn from_sequence(values: impl IntoIterator<Item = u64>) -> Self {
            Self {
                inner: Arc::new(Mutex::new(RngState::Sequence(
                    values.into_iter().collect(),
                ))),
            }
        }

        /// Create a deterministic `FakeRng` backed by SplitMix64 seeded with `seed`.
        pub fn new_seeded(seed: u64) -> Self {
            Self {
                inner: Arc::new(Mutex::new(RngState::Seeded(seed))),
            }
        }
    }

    impl RngPort for FakeRng {
        fn next_u64(&self) -> u64 {
            let mut state = lock_unpoisoned(&self.inner);
            match &mut *state {
                RngState::Sequence(queue) => queue.pop_front().unwrap_or(0),
                RngState::Seeded(s) => {
                    *s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
                    let mut z = *s;
                    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                    z ^ (z >> 31)
                }
            }
        }
    }

    #[derive(Debug, Default)]
    struct PublisherState {
        events: Vec<CoreEvent>,
        max_events: Option<usize>,
        closed: bool,
    }

    /// In-memory `EventPublisher` that records published events for assertions.
    ///
    /// Clones share the same underlying state.
    #[derive(Clone, Debug, Default)]
    pub struct RecordingEventPublisher {
        inner: Arc<Mutex<PublisherState>>,
    }

    impl RecordingEventPublisher {
        /// Create an unbounded `RecordingEventPublisher`.
        pub fn new() -> Self {
            Self::default()
        }

        /// Create a `RecordingEventPublisher` capped at `max_events`.
        pub fn with_capacity(max_events: usize) -> Self {
            Self {
                inner: Arc::new(Mutex::new(PublisherState {
                    events: Vec::with_capacity(max_events),
                    max_events: Some(max_events),
                    closed: false,
                })),
            }
        }

        /// Mark the publisher as closed so subsequent publishes return [`PortError::Closed`].
        pub fn close(&self) {
            lock_unpoisoned(&self.inner).closed = true;
        }

        /// Return a snapshot of all currently recorded events.
        pub fn events(&self) -> Vec<CoreEvent> {
            lock_unpoisoned(&self.inner).events.clone()
        }

        /// Remove all recorded events without changing the closed flag or capacity.
        pub fn clear(&self) {
            lock_unpoisoned(&self.inner).events.clear();
        }
    }

    impl EventPublisher for RecordingEventPublisher {
        fn publish(&self, event: CoreEvent) -> Result<(), PortError> {
            let mut state = lock_unpoisoned(&self.inner);
            if state.closed {
                return Err(PortError::Closed);
            }
            if matches!(state.max_events, Some(cap) if state.events.len() >= cap) {
                return Err(PortError::Full);
            }
            state.events.push(event);
            Ok(())
        }
    }
}

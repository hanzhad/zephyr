//! Kernel client/core protocol v1 commands, snapshots, and events.

use serde::{Deserialize, Serialize};

use crate::common::{DeviceId, KeyCode, PlaybackGen};
use crate::os::AudioRoute;

/// Current kernel wire protocol version.
pub const KERNEL_PROTOCOL_VERSION: u32 = 1;

/// Negotiated kernel protocol version descriptor.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelProtocol {
    pub version: u32,
}

impl KernelProtocol {
    /// Returns the v1 kernel protocol descriptor.
    pub fn v1() -> Self {
        Self {
            version: KERNEL_PROTOCOL_VERSION,
        }
    }
}

/// Audio control commands exempt from [PlaybackGen] fencing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioControlCmd {
    SetVolume { level_pct: u8 },
    SetMute { muted: bool },
    SelectDevice { device_id: DeviceId },
}

/// Commands sent from UI/remote clients to the kernel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientCommand {
    Play {
        media_id: String,
        gen: PlaybackGen,
    },
    Stop {
        expected_gen: PlaybackGen,
    },
    Pause {
        expected_gen: PlaybackGen,
    },
    Resume {
        expected_gen: PlaybackGen,
    },
    Seek {
        expected_gen: PlaybackGen,
        position_sec: u64,
    },
    AudioControl(AudioControlCmd),
    Resync {
        since_rev: u64,
    },
    HardwareKey(KeyCode),
}

/// Severity/category of toast notification emitted by the kernel.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToastKind {
    Info,
    Warning,
    Error,
    AudioFallback,
}

/// High-level playback lifecycle phase.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlaybackPhase {
    Idle,
    Resolving,
    Buffering,
    Playing,
    Paused,
    Error,
}

/// Snapshot of current playback state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackSnapshot {
    pub phase: PlaybackPhase,
    pub gen: PlaybackGen,
    pub media_id: Option<String>,
    pub position_sec: u64,
}

/// Snapshot of current audio mixer and routing state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioSnapshot {
    pub volume_pct: u8,
    pub muted: bool,
    pub active_route: AudioRoute,
    pub is_fallback: bool,
}

/// Events broadcast from the kernel core to connected clients.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoreEvent {
    Toast {
        kind: ToastKind,
        message: String,
    },
    PlaybackState {
        state_rev: u64,
        snapshot: PlaybackSnapshot,
    },
    AudioState {
        state_rev: u64,
        snapshot: AudioSnapshot,
    },
    HardwareKey(KeyCode),
}

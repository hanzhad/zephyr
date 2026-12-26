//! OS audio routing and hardware event contracts.

use serde::{Deserialize, Serialize};

use crate::common::{DeviceId, KeyCode};

/// Kind of audio output route.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioOutputKind {
    Preferred,
    Bluetooth,
    Hdmi,
    Jack,
    Null,
}

/// Active or candidate audio output route descriptor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioRoute {
    pub kind: AudioOutputKind,
    pub device_id: DeviceId,
    pub label: String,
}

/// Errors returned by OS audio operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    NoHardwareMixer,
    DeviceUnavailable { device_id: DeviceId, reason: String },
    StreamFailed { reason: String },
}

/// Asynchronous events emitted by the OS/HAL layer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OsEvent {
    AudioRouteLost {
        device_id: DeviceId,
        reason: String,
    },
    AudioRouteChanged {
        route: AudioRoute,
        is_fallback: bool,
    },
    HardwareKey(KeyCode),
}
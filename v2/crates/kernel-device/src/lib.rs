//! Pure device state coordinator (`DeviceService`) over [`DevicePorts`].

use std::fmt;

/// Physical or logical audio output route kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioRouteKind {
    Hdmi,
    Bluetooth,
    Jack,
}

/// Metadata describing an audio output route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioRouteInfo {
    pub kind: AudioRouteKind,
    pub device_id: String,
    pub label: String,
}

/// Point-in-time snapshot of network connectivity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkSnapshot {
    pub connected: bool,
    pub interface: Option<String>,
    pub ssid: Option<String>,
    pub signal_dbm: Option<i32>,
}

/// Errors returned by [`DevicePorts`] and [`DeviceService`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceError {
    DeviceUnavailable { device_id: String, reason: String },
    PortFailure { reason: String },
    NetworkUnavailable { reason: String },
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeviceUnavailable { device_id, reason } => {
                write!(f, "device unavailable ({device_id}): {reason}")
            }
            Self::PortFailure { reason } => write!(f, "device port failure: {reason}"),
            Self::NetworkUnavailable { reason } => write!(f, "network unavailable: {reason}"),
        }
    }
}

impl std::error::Error for DeviceError {}

/// Current state snapshot maintained by [`DeviceService`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceSnapshot {
    pub volume_pct: u8,
    pub muted: bool,
    pub active_route: AudioRouteInfo,
    pub preferred_device_id: Option<String>,
    pub is_fallback: bool,
    pub network: NetworkSnapshot,
}

/// Platform-facing port interface for audio and network control.
pub trait DevicePorts {
    fn apply_volume(&self, level_pct: u8) -> Result<(), DeviceError>;
    fn apply_mute(&self, muted: bool) -> Result<(), DeviceError>;
    fn select_audio_route(&self, device_id: &str) -> Result<AudioRouteInfo, DeviceError>;
    fn network_status(&self) -> Result<NetworkSnapshot, DeviceError>;
}

/// Coordinates device volume, mute, audio routing, and network status state.
pub struct DeviceService<P: DevicePorts> {
    ports: P,
    snapshot: DeviceSnapshot,
}

impl<P: DevicePorts> DeviceService<P> {
    /// Creates a new service initialized with `initial_route`, unmuted, and default network state.
    pub fn new(ports: P, initial_route: AudioRouteInfo) -> Self {
        Self {
            ports,
            snapshot: DeviceSnapshot {
                volume_pct: 0,
                muted: false,
                active_route: initial_route,
                preferred_device_id: None,
                is_fallback: false,
                network: NetworkSnapshot::default(),
            },
        }
    }

    /// Returns the latest committed device snapshot.
    pub fn snapshot(&self) -> &DeviceSnapshot {
        &self.snapshot
    }

    /// Clamps `level_pct` to `0..=100`, applies it via ports, and commits on success.
    pub fn set_volume(&mut self, level_pct: u8) -> Result<u8, DeviceError> {
        let clamped = level_pct.min(100);
        self.ports.apply_volume(clamped)?;
        self.snapshot.volume_pct = clamped;
        Ok(clamped)
    }

    /// Applies `muted` via ports and commits the updated mute state on success.
    pub fn set_mute(&mut self, muted: bool) -> Result<bool, DeviceError> {
        self.ports.apply_mute(muted)?;
        self.snapshot.muted = muted;
        Ok(muted)
    }

    /// Toggles the current mute state via ports and commits on success.
    pub fn toggle_mute(&mut self) -> Result<bool, DeviceError> {
        self.set_mute(!self.snapshot.muted)
    }

    /// Selects the requested audio route via ports and records it as the preferred device on success.
    pub fn select_audio_route(&mut self, device_id: &str) -> Result<AudioRouteInfo, DeviceError> {
        let route = self.ports.select_audio_route(device_id)?;
        self.snapshot.active_route = route.clone();
        self.snapshot.preferred_device_id = Some(device_id.to_owned());
        self.snapshot.is_fallback = false;
        Ok(route)
    }

    /// Updates the active route snapshot in response to an external route-change notification.
    ///
    /// Does not invoke [`DevicePorts::select_audio_route`].
    pub fn on_audio_route_changed(&mut self, route: AudioRouteInfo, is_fallback: bool) {
        self.snapshot.active_route = route;
        self.snapshot.is_fallback = is_fallback;
    }

    /// Queries current network status via ports and commits the snapshot on success.
    pub fn refresh_network_status(&mut self) -> Result<NetworkSnapshot, DeviceError> {
        let network = self.ports.network_status()?;
        self.snapshot.network = network.clone();
        Ok(network)
    }
}

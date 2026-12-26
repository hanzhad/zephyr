//! Bluetooth adapter port and offline fake for Zephyr v2.
//!
//! `hal-bluetooth` is the sole crate permitted to wrap BlueZ / D-Bus (`zbus`).
//! Pure `std` implementation with [`FakeBluetoothAdapter`] for offline tests.

use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::sync::Mutex;

/// Snapshot of a Bluetooth device discovered or managed by the adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtDevice {
    /// Bluetooth MAC address (for example `"AA:BB:CC:DD:EE:01"`).
    pub address: String,
    /// Human-readable device name.
    pub name: String,
    /// Whether the device is paired with the local adapter.
    pub paired: bool,
    /// Whether the device is currently connected.
    pub connected: bool,
    /// Whether the device exposes an A2DP audio sink profile.
    pub is_a2dp_sink: bool,
}

/// Status of a device's A2DP audio sink profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum A2dpSinkStatus {
    /// A2DP sink is supported but not currently connected.
    Disconnected,
    /// A2DP sink connection is in progress.
    Connecting,
    /// A2DP sink is connected and ready for audio playback.
    Ready,
    /// Device does not expose an A2DP audio sink profile.
    Unavailable,
}

/// Errors returned by [`BluetoothPort`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BtError {
    /// Local Bluetooth adapter is missing, powered off, or otherwise unavailable.
    AdapterUnavailable { reason: String },
    /// No known device matched the requested Bluetooth address.
    DeviceNotFound { address: String },
    /// Connecting to the target device failed.
    ConnectionFailed { address: String, reason: String },
    /// Disconnecting from the target device failed.
    DisconnectFailed { address: String, reason: String },
    /// Underlying BlueZ / D-Bus transport error.
    BusError { reason: String },
}

impl fmt::Display for BtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AdapterUnavailable { reason } => {
                write!(f, "bluetooth adapter unavailable: {reason}")
            }
            Self::DeviceNotFound { address } => {
                write!(f, "bluetooth device not found: {address}")
            }
            Self::ConnectionFailed { address, reason } => {
                write!(f, "failed to connect bluetooth device {address}: {reason}")
            }
            Self::DisconnectFailed { address, reason } => {
                write!(
                    f,
                    "failed to disconnect bluetooth device {address}: {reason}"
                )
            }
            Self::BusError { reason } => write!(f, "bluetooth bus error: {reason}"),
        }
    }
}

impl Error for BtError {}

/// Hardware port wrapping Bluetooth adapter discovery, pairing, and A2DP state.
pub trait BluetoothPort: Send + Sync {
    /// Scans for nearby and known Bluetooth devices.
    fn scan(&mut self) -> Result<Vec<BtDevice>, BtError>;

    /// Lists all paired Bluetooth devices.
    fn list_paired(&self) -> Result<Vec<BtDevice>, BtError>;

    /// Connects to the device with the given Bluetooth address.
    fn connect(&mut self, address: &str) -> Result<(), BtError>;

    /// Disconnects from the device with the given Bluetooth address.
    fn disconnect(&mut self, address: &str) -> Result<(), BtError>;

    /// Queries the A2DP sink status for the device with the given Bluetooth address.
    fn a2dp_sink_status(&self, address: &str) -> Result<A2dpSinkStatus, BtError>;

    /// Writes interleaved PCM `i16` samples to the connected A2DP sink.
    fn write_a2dp_frames(&self, _address: &str, _samples: &[i16]) -> Result<usize, BtError> {
        Err(BtError::AdapterUnavailable {
            reason: "A2DP frame writing is not implemented by this adapter".to_string(),
        })
    }
}

/// In-memory offline implementation of [`BluetoothPort`] for tests and callers.
#[derive(Debug)]
pub struct FakeBluetoothAdapter {
    devices: Vec<BtDevice>,
    a2dp_overrides: HashMap<String, A2dpSinkStatus>,
    injected_error: Option<BtError>,
    recorded_frames: Mutex<Vec<i16>>,
}

impl Clone for FakeBluetoothAdapter {
    fn clone(&self) -> Self {
        let frames = self
            .recorded_frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        Self {
            devices: self.devices.clone(),
            a2dp_overrides: self.a2dp_overrides.clone(),
            injected_error: self.injected_error.clone(),
            recorded_frames: Mutex::new(frames),
        }
    }
}

impl FakeBluetoothAdapter {
    /// Creates a new fake adapter seeded with the provided devices.
    pub fn new(devices: Vec<BtDevice>) -> Self {
        Self {
            devices,
            a2dp_overrides: HashMap::new(),
            injected_error: None,
            recorded_frames: Mutex::new(Vec::new()),
        }
    }

    /// Overrides the reported [`A2dpSinkStatus`] for the given device address.
    pub fn set_a2dp_status(&mut self, address: impl Into<String>, status: A2dpSinkStatus) {
        self.a2dp_overrides.insert(address.into(), status);
    }

    /// Injects an error to be returned by subsequent [`BluetoothPort`] calls, or clears it with `None`.
    pub fn inject_error(&mut self, error: Option<BtError>) {
        self.injected_error = error;
    }

    /// Returns a snapshot of all PCM samples submitted via [`BluetoothPort::write_a2dp_frames`].
    pub fn recorded_frames(&self) -> Vec<i16> {
        self.recorded_frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn check_error(&self) -> Result<(), BtError> {
        if let Some(err) = &self.injected_error {
            return Err(err.clone());
        }
        Ok(())
    }

    fn device_index(&self, address: &str) -> Result<usize, BtError> {
        self.devices
            .iter()
            .position(|d| d.address == address)
            .ok_or_else(|| BtError::DeviceNotFound {
                address: address.to_string(),
            })
    }
}

impl BluetoothPort for FakeBluetoothAdapter {
    fn scan(&mut self) -> Result<Vec<BtDevice>, BtError> {
        self.check_error()?;
        Ok(self.devices.clone())
    }

    fn list_paired(&self) -> Result<Vec<BtDevice>, BtError> {
        self.check_error()?;
        Ok(self
            .devices
            .iter()
            .filter(|d| d.paired)
            .cloned()
            .collect())
    }

    fn connect(&mut self, address: &str) -> Result<(), BtError> {
        self.check_error()?;
        let idx = self.device_index(address)?;
        self.devices[idx].connected = true;
        self.a2dp_overrides.remove(address);
        Ok(())
    }

    fn disconnect(&mut self, address: &str) -> Result<(), BtError> {
        self.check_error()?;
        let idx = self.device_index(address)?;
        self.devices[idx].connected = false;
        self.a2dp_overrides.remove(address);
        Ok(())
    }

    fn a2dp_sink_status(&self, address: &str) -> Result<A2dpSinkStatus, BtError> {
        self.check_error()?;
        let idx = self.device_index(address)?;
        if let Some(status) = self.a2dp_overrides.get(address) {
            return Ok(*status);
        }
        let device = &self.devices[idx];
        if !device.is_a2dp_sink {
            Ok(A2dpSinkStatus::Unavailable)
        } else if device.connected {
            Ok(A2dpSinkStatus::Ready)
        } else {
            Ok(A2dpSinkStatus::Disconnected)
        }
    }

    fn write_a2dp_frames(&self, address: &str, samples: &[i16]) -> Result<usize, BtError> {
        self.check_error()?;
        let _idx = self.device_index(address)?;
        self.recorded_frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend_from_slice(samples);
        Ok(samples.len())
    }
}

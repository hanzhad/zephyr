//! OS audio output routing, canonical fallback chain, and software mixer caching.

use contracts::common::DeviceId;
use contracts::os::{AudioError, AudioOutputKind, AudioRoute, OsEvent};

const FALLBACK_CHAIN: [AudioOutputKind; 5] = [
    AudioOutputKind::Preferred,
    AudioOutputKind::Bluetooth,
    AudioOutputKind::Hdmi,
    AudioOutputKind::Jack,
    AudioOutputKind::Null,
];

/// Abstraction over a concrete audio output sink.
pub trait AudioOutput: Send + Sync {
    /// Returns the static route descriptor for this output.
    fn route(&self) -> AudioRoute;
    /// Reports whether the output is currently available for opening.
    fn is_available(&self) -> bool;
    /// Opens the output stream for playback.
    fn open(&mut self) -> Result<(), AudioError>;
    /// Sets the hardware mixer volume (0..=100).
    fn set_volume(&mut self, volume: u8) -> Result<(), AudioError>;
    /// Sets the hardware mixer mute state.
    fn set_muted(&mut self, muted: bool) -> Result<(), AudioError>;
}

/// Manages registered audio outputs, fallback selection, route loss recovery,
/// and cached volume/mute state across hardware mixerless sinks.
pub struct AudioRouter {
    outputs: Vec<Box<dyn AudioOutput>>,
    active_index: Option<usize>,
    active_route: Option<AudioRoute>,
    lost_indices: Vec<usize>,
    volume: u8,
    muted: bool,
    has_cached_volume: bool,
    has_cached_muted: bool,
}

impl AudioRouter {
    /// Creates a new router managing the provided audio outputs.
    pub fn new(outputs: Vec<Box<dyn AudioOutput>>) -> Self {
        Self {
            outputs,
            active_index: None,
            active_route: None,
            lost_indices: Vec::new(),
            volume: 100,
            muted: false,
            has_cached_volume: false,
            has_cached_muted: false,
        }
    }

    /// Returns the canonical audio output fallback priority order.
    pub fn fallback_chain() -> &'static [AudioOutputKind] {
        &FALLBACK_CHAIN
    }

    /// Returns the currently active audio route, if any.
    pub fn active_route(&self) -> Option<&AudioRoute> {
        self.active_route.as_ref()
    }

    /// Returns the cached volume level.
    pub fn volume(&self) -> u8 {
        self.volume
    }

    /// Returns the cached mute state.
    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// Selects and opens the highest-priority available audio output.
    pub fn select_best(&mut self) -> Result<Vec<OsEvent>, AudioError> {
        self.lost_indices.clear();
        if let Some((idx, route, is_fallback)) = self.open_best(None) {
            self.active_index = Some(idx);
            self.active_route = Some(route.clone());
            self.apply_cached_mixer_state(idx);
            Ok(vec![OsEvent::AudioRouteChanged { route, is_fallback }])
        } else {
            self.active_index = None;
            self.active_route = None;
            Err(AudioError::DeviceUnavailable {
                device_id: DeviceId("none".to_string()),
                reason: "no audio outputs available".to_string(),
            })
        }
    }

    /// Handles loss of the active audio route by falling back to the next
    /// highest-priority available output and emitting AudioRouteLost followed
    /// by AudioRouteChanged with is_fallback = true.
    pub fn handle_route_lost(
        &mut self,
        reason: impl Into<String>,
    ) -> Result<Vec<OsEvent>, AudioError> {
        let reason = reason.into();
        let Some(lost_route) = self.active_route.take() else {
            return Err(AudioError::DeviceUnavailable {
                device_id: DeviceId("none".to_string()),
                reason: "no active audio route".to_string(),
            });
        };
        let lost_idx = self.active_index.take();
        if let Some(idx) = lost_idx {
            if !self.lost_indices.contains(&idx) {
                self.lost_indices.push(idx);
            }
        }
        let lost_id = lost_route.device_id;
        let lost_event = OsEvent::AudioRouteLost {
            device_id: lost_id.clone(),
            reason,
        };

        let excluded = lost_idx.map(|idx| (idx, lost_id.clone()));
        if let Some((idx, route, _)) = self.open_best(excluded.as_ref()) {
            self.active_index = Some(idx);
            self.active_route = Some(route.clone());
            self.apply_cached_mixer_state(idx);
            Ok(vec![
                lost_event,
                OsEvent::AudioRouteChanged {
                    route,
                    is_fallback: true,
                },
            ])
        } else {
            Err(AudioError::DeviceUnavailable {
                device_id: lost_id,
                reason: "no fallback audio output available".to_string(),
            })
        }
    }

    /// Caches the requested volume and forwards it to the active output.
    pub fn set_volume(&mut self, volume: u8) -> Result<(), AudioError> {
        self.volume = volume;
        self.has_cached_volume = true;
        if let Some(idx) = self.active_index {
            self.outputs[idx].set_volume(volume)
        } else {
            Ok(())
        }
    }

    /// Caches the requested mute state and forwards it to the active output.
    pub fn set_muted(&mut self, muted: bool) -> Result<(), AudioError> {
        self.muted = muted;
        self.has_cached_muted = true;
        if let Some(idx) = self.active_index {
            self.outputs[idx].set_muted(muted)
        } else {
            Ok(())
        }
    }

    fn open_best(
        &mut self,
        excluded: Option<&(usize, DeviceId)>,
    ) -> Option<(usize, AudioRoute, bool)> {
        for &kind in Self::fallback_chain() {
            for idx in 0..self.outputs.len() {
                if self.lost_indices.contains(&idx) {
                    continue;
                }
                if let Some((ex_idx, ex_id)) = excluded {
                    if idx == *ex_idx {
                        continue;
                    }
                    if self.outputs[idx].route().device_id == *ex_id {
                        continue;
                    }
                }
                if self.outputs[idx].route().kind != kind {
                    continue;
                }
                if !self.outputs[idx].is_available() {
                    continue;
                }
                if self.outputs[idx].open().is_ok() {
                    let route = self.outputs[idx].route();
                    let is_fallback = kind != AudioOutputKind::Preferred;
                    return Some((idx, route, is_fallback));
                }
            }
        }
        None
    }

    fn apply_cached_mixer_state(&mut self, idx: usize) {
        if self.has_cached_volume {
            let _ = self.outputs[idx].set_volume(self.volume);
        }
        if self.has_cached_muted {
            let _ = self.outputs[idx].set_muted(self.muted);
        }
    }
}

/// Silent fallback [`AudioOutput`] that always reports available and accepts
/// open, volume, and mute operations without touching hardware.
#[derive(Debug, Clone)]
pub struct NullAudioOutput {
    device_id: DeviceId,
    volume: u8,
    muted: bool,
    open: bool,
}

impl Default for NullAudioOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl NullAudioOutput {
    /// Creates a new null audio output targeting `"null"`.
    pub fn new() -> Self {
        Self {
            device_id: DeviceId("null".to_owned()),
            volume: 100,
            muted: false,
            open: false,
        }
    }

    /// Returns whether `open()` has been called on this output.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Returns the last volume written to this output (`0..=100`).
    pub fn volume(&self) -> u8 {
        self.volume
    }

    /// Returns the last mute state written to this output.
    pub fn is_muted(&self) -> bool {
        self.muted
    }
}

impl AudioOutput for NullAudioOutput {
    fn route(&self) -> AudioRoute {
        AudioRoute {
            kind: AudioOutputKind::Null,
            device_id: self.device_id.clone(),
            label: "Null".to_owned(),
        }
    }

    fn is_available(&self) -> bool {
        true
    }

    fn open(&mut self) -> Result<(), AudioError> {
        self.open = true;
        Ok(())
    }

    fn set_volume(&mut self, volume: u8) -> Result<(), AudioError> {
        self.volume = volume.min(100);
        Ok(())
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), AudioError> {
        self.muted = muted;
        Ok(())
    }
}

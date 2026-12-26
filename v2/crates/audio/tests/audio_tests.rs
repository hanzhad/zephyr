//! Acceptance tests for `audio` (`AudioOutput` trait and `AudioRouter`).
//!
//! Required dependencies in `v2/crates/audio/Cargo.toml`:
//! ```toml
//! [dependencies]
//! contracts = { path = "../contracts" }
//!
//! [dev-dependencies]
//! ct-kernel-os = { path = "../ct-kernel-os" }
//! ```
//!
//! Expected public API exported from `audio`:
//! ```ignore
//! use contracts::os::{AudioError, AudioOutputKind, AudioRoute, OsEvent};
//!
//! pub trait AudioOutput: Send + Sync {
//!     fn route(&self) -> AudioRoute;
//!     fn is_available(&self) -> bool;
//!     fn open(&mut self) -> Result<(), AudioError>;
//!     fn set_volume(&mut self, volume: u8) -> Result<(), AudioError>;
//!     fn set_muted(&mut self, muted: bool) -> Result<(), AudioError>;
//! }
//!
//! pub struct AudioRouter { /* ... */ }
//!
//! impl AudioRouter {
//!     pub fn new(outputs: Vec<Box<dyn AudioOutput>>) -> Self;
//!     pub fn fallback_chain() -> &'static [AudioOutputKind];
//!     pub fn active_route(&self) -> Option<&AudioRoute>;
//!     pub fn volume(&self) -> u8;
//!     pub fn is_muted(&self) -> bool;
//!     pub fn select_best(&mut self) -> Result<Vec<OsEvent>, AudioError>;
//!     pub fn handle_route_lost(
//!         &mut self,
//!         reason: impl Into<String>,
//!     ) -> Result<Vec<OsEvent>, AudioError>;
//!     pub fn set_volume(&mut self, volume: u8) -> Result<(), AudioError>;
//!     pub fn set_muted(&mut self, muted: bool) -> Result<(), AudioError>;
//! }
//! ```

use std::sync::{Arc, Mutex};

use audio::{AudioOutput, AudioRouter};
use contracts::common::{DeviceId, PlaybackGen};
use contracts::os::{AudioError, AudioOutputKind, AudioRoute, OsEvent};
use ct_kernel_os::{verify_audio_route_loss_fallback, verify_no_hardware_mixer_error};

#[derive(Default)]
struct FakeState {
    available: bool,
    open_fails: bool,
    no_hw_mixer: bool,
    open_count: usize,
    last_volume: Option<u8>,
    last_muted: Option<bool>,
}

struct FakeOutput {
    route: AudioRoute,
    state: Arc<Mutex<FakeState>>,
}

impl FakeOutput {
    fn new(
        kind: AudioOutputKind,
        id: &str,
        label: &str,
        available: bool,
    ) -> (Box<dyn AudioOutput>, Arc<Mutex<FakeState>>) {
        let state = Arc::new(Mutex::new(FakeState {
            available,
            ..FakeState::default()
        }));
        let out = Self {
            route: AudioRoute {
                kind,
                device_id: DeviceId(id.to_string()),
                label: label.to_string(),
            },
            state: Arc::clone(&state),
        };
        (Box::new(out), state)
    }
}

impl AudioOutput for FakeOutput {
    fn route(&self) -> AudioRoute {
        self.route.clone()
    }

    fn is_available(&self) -> bool {
        self.state.lock().unwrap().available
    }

    fn open(&mut self) -> Result<(), AudioError> {
        let mut s = self.state.lock().unwrap();
        s.open_count += 1;
        if s.open_fails {
            Err(AudioError::StreamFailed {
                reason: "open failed".to_string(),
            })
        } else {
            Ok(())
        }
    }

    fn set_volume(&mut self, volume: u8) -> Result<(), AudioError> {
        let mut s = self.state.lock().unwrap();
        if s.no_hw_mixer {
            Err(AudioError::NoHardwareMixer)
        } else {
            s.last_volume = Some(volume);
            Ok(())
        }
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), AudioError> {
        let mut s = self.state.lock().unwrap();
        if s.no_hw_mixer {
            Err(AudioError::NoHardwareMixer)
        } else {
            s.last_muted = Some(muted);
            Ok(())
        }
    }
}

#[test]
fn fallback_chain_matches_canonical_order() {
    assert_eq!(
        AudioRouter::fallback_chain(),
        &[
            AudioOutputKind::Preferred,
            AudioOutputKind::Bluetooth,
            AudioOutputKind::Hdmi,
            AudioOutputKind::Jack,
            AudioOutputKind::Null,
        ]
    );
}

#[test]
fn select_best_chooses_highest_priority_regardless_of_registration_order() {
    let (null, _) = FakeOutput::new(AudioOutputKind::Null, "null-0", "Null Sink", true);
    let (jack, _) = FakeOutput::new(AudioOutputKind::Jack, "jack-0", "Headphones", true);
    let (hdmi, _) = FakeOutput::new(AudioOutputKind::Hdmi, "hdmi-0", "HDMI Out", true);
    let (bt, _) = FakeOutput::new(AudioOutputKind::Bluetooth, "bt-0", "BT Speaker", true);
    let (pref, pref_state) =
        FakeOutput::new(AudioOutputKind::Preferred, "pref-0", "Preferred", true);

    let mut router = AudioRouter::new(vec![null, jack, hdmi, bt, pref]);
    let events = router.select_best().expect("select_best should succeed");

    assert_eq!(
        router.active_route().map(|r| r.kind),
        Some(AudioOutputKind::Preferred)
    );
    assert_eq!(pref_state.lock().unwrap().open_count, 1);
    assert_eq!(
        events,
        vec![OsEvent::AudioRouteChanged {
            route: AudioRoute {
                kind: AudioOutputKind::Preferred,
                device_id: DeviceId("pref-0".to_string()),
                label: "Preferred".to_string(),
            },
            is_fallback: false,
        }]
    );
}

#[test]
fn select_best_falls_back_in_canonical_order() {
    let cases = [
        (false, true, true, true, AudioOutputKind::Bluetooth, "bt-0"),
        (false, false, true, true, AudioOutputKind::Hdmi, "hdmi-0"),
        (false, false, false, true, AudioOutputKind::Jack, "jack-0"),
        (false, false, false, false, AudioOutputKind::Null, "null-0"),
    ];

    for (pref_ok, bt_ok, hdmi_ok, jack_ok, expected_kind, expected_id) in cases {
        let (pref, _) = FakeOutput::new(AudioOutputKind::Preferred, "pref-0", "Pref", pref_ok);
        let (bt, _) = FakeOutput::new(AudioOutputKind::Bluetooth, "bt-0", "BT", bt_ok);
        let (hdmi, _) = FakeOutput::new(AudioOutputKind::Hdmi, "hdmi-0", "HDMI", hdmi_ok);
        let (jack, _) = FakeOutput::new(AudioOutputKind::Jack, "jack-0", "Jack", jack_ok);
        let (null, _) = FakeOutput::new(AudioOutputKind::Null, "null-0", "Null", true);

        let mut router = AudioRouter::new(vec![null, jack, hdmi, bt, pref]);
        let events = router.select_best().expect("fallback should succeed");

        assert_eq!(router.active_route().map(|r| r.kind), Some(expected_kind));
        assert_eq!(events.len(), 1);
        match &events[0] {
            OsEvent::AudioRouteChanged { route, is_fallback } => {
                assert_eq!(route.kind, expected_kind);
                assert_eq!(route.device_id, DeviceId(expected_id.to_string()));
                assert!(*is_fallback);
            }
            other => panic!("expected AudioRouteChanged, got {other:?}"),
        }
    }
}

#[test]
fn select_best_skips_output_whose_open_fails() {
    let (pref, pref_state) =
        FakeOutput::new(AudioOutputKind::Preferred, "pref-0", "Preferred", true);
    pref_state.lock().unwrap().open_fails = true;
    let (bt, bt_state) = FakeOutput::new(AudioOutputKind::Bluetooth, "bt-0", "BT Speaker", true);
    let (null, _) = FakeOutput::new(AudioOutputKind::Null, "null-0", "Null Sink", true);

    let mut router = AudioRouter::new(vec![pref, bt, null]);
    let events = router.select_best().expect("should skip broken output");

    assert_eq!(pref_state.lock().unwrap().open_count, 1);
    assert_eq!(bt_state.lock().unwrap().open_count, 1);
    assert_eq!(
        router.active_route().map(|r| r.kind),
        Some(AudioOutputKind::Bluetooth)
    );
    assert_eq!(
        events,
        vec![OsEvent::AudioRouteChanged {
            route: AudioRoute {
                kind: AudioOutputKind::Bluetooth,
                device_id: DeviceId("bt-0".to_string()),
                label: "BT Speaker".to_string(),
            },
            is_fallback: true,
        }]
    );
}

#[test]
fn handle_route_lost_emits_lost_and_fallback_changed_and_passes_contract_check() {
    let (bt, bt_state) = FakeOutput::new(AudioOutputKind::Bluetooth, "bt-0", "BT Speaker", true);
    let (hdmi, _) = FakeOutput::new(AudioOutputKind::Hdmi, "hdmi-0", "HDMI Out", true);
    let (null, _) = FakeOutput::new(AudioOutputKind::Null, "null-0", "Null Sink", true);

    let mut router = AudioRouter::new(vec![bt, hdmi, null]);
    router.select_best().expect("initial selection");
    assert_eq!(
        router.active_route().map(|r| r.device_id.clone()),
        Some(DeviceId("bt-0".to_string()))
    );

    bt_state.lock().unwrap().available = false;
    let events = router
        .handle_route_lost("disconnected")
        .expect("fallback should succeed");

    assert_eq!(events.len(), 2);
    assert_eq!(
        events[0],
        OsEvent::AudioRouteLost {
            device_id: DeviceId("bt-0".to_string()),
            reason: "disconnected".to_string(),
        }
    );
    assert_eq!(
        events[1],
        OsEvent::AudioRouteChanged {
            route: AudioRoute {
                kind: AudioOutputKind::Hdmi,
                device_id: DeviceId("hdmi-0".to_string()),
                label: "HDMI Out".to_string(),
            },
            is_fallback: true,
        }
    );
    assert!(
        verify_audio_route_loss_fallback(&events[0], &events[1], PlaybackGen(1), PlaybackGen(2))
            .is_ok()
    );
    assert_eq!(
        router.active_route().map(|r| r.kind),
        Some(AudioOutputKind::Hdmi)
    );
}

#[test]
fn handle_route_lost_chains_to_null_sink() {
    let (pref, pref_s) = FakeOutput::new(AudioOutputKind::Preferred, "pref-0", "Pref", true);
    let (bt, bt_s) = FakeOutput::new(AudioOutputKind::Bluetooth, "bt-0", "BT", true);
    let (hdmi, hdmi_s) = FakeOutput::new(AudioOutputKind::Hdmi, "hdmi-0", "HDMI", true);
    let (jack, jack_s) = FakeOutput::new(AudioOutputKind::Jack, "jack-0", "Jack", true);
    let (null, _) = FakeOutput::new(AudioOutputKind::Null, "null-0", "Null", true);

    let mut router = AudioRouter::new(vec![pref, bt, hdmi, jack, null]);
    router.select_best().expect("initial selection");

    let transitions = [
        (pref_s, AudioOutputKind::Bluetooth, PlaybackGen(1), PlaybackGen(2)),
        (bt_s, AudioOutputKind::Hdmi, PlaybackGen(2), PlaybackGen(3)),
        (hdmi_s, AudioOutputKind::Jack, PlaybackGen(3), PlaybackGen(4)),
        (jack_s, AudioOutputKind::Null, PlaybackGen(4), PlaybackGen(5)),
    ];

    for (lost_state, expected_kind, prev_gen, next_gen) in transitions {
        lost_state.lock().unwrap().available = false;
        let events = router
            .handle_route_lost("unplugged")
            .expect("transition should fall back");
        assert_eq!(events.len(), 2);
        assert!(verify_audio_route_loss_fallback(&events[0], &events[1], prev_gen, next_gen).is_ok());
        assert_eq!(router.active_route().map(|r| r.kind), Some(expected_kind));
    }
}

#[test]
fn set_volume_and_muted_cache_state_on_no_hardware_mixer() {
    let (hdmi, hdmi_state) = FakeOutput::new(AudioOutputKind::Hdmi, "hdmi-0", "HDMI Out", true);
    hdmi_state.lock().unwrap().no_hw_mixer = true;
    let (null, _) = FakeOutput::new(AudioOutputKind::Null, "null-0", "Null Sink", true);

    let mut router = AudioRouter::new(vec![hdmi, null]);
    router.select_best().expect("initial selection");

    let vol_err = router
        .set_volume(65)
        .expect_err("should surface NoHardwareMixer");
    assert!(verify_no_hardware_mixer_error(&vol_err).is_ok());
    assert_eq!(router.volume(), 65);

    let mute_err = router
        .set_muted(true)
        .expect_err("should surface NoHardwareMixer");
    assert!(verify_no_hardware_mixer_error(&mute_err).is_ok());
    assert!(router.is_muted());
}

#[test]
fn cached_volume_and_muted_persist_and_reapply_on_fallback() {
    let (hdmi, hdmi_state) = FakeOutput::new(AudioOutputKind::Hdmi, "hdmi-0", "HDMI Out", true);
    hdmi_state.lock().unwrap().no_hw_mixer = true;
    let (jack, jack_state) = FakeOutput::new(AudioOutputKind::Jack, "jack-0", "Headphones", true);

    let mut router = AudioRouter::new(vec![hdmi, jack]);
    router.select_best().expect("initial selection");

    let vol_err = router
        .set_volume(42)
        .expect_err("hdmi has no hardware mixer");
    assert!(verify_no_hardware_mixer_error(&vol_err).is_ok());
    let mute_err = router
        .set_muted(true)
        .expect_err("hdmi has no hardware mixer");
    assert!(verify_no_hardware_mixer_error(&mute_err).is_ok());

    hdmi_state.lock().unwrap().available = false;
    let events = router
        .handle_route_lost("cable removed")
        .expect("should fall back to jack");

    assert_eq!(events.len(), 2);
    assert!(
        verify_audio_route_loss_fallback(&events[0], &events[1], PlaybackGen(1), PlaybackGen(2))
            .is_ok()
    );
    assert_eq!(router.volume(), 42);
    assert!(router.is_muted());
    assert_eq!(jack_state.lock().unwrap().last_volume, Some(42));
    assert_eq!(jack_state.lock().unwrap().last_muted, Some(true));
}

#[test]
fn select_best_returns_error_when_no_outputs_available() {
    let mut router = AudioRouter::new(vec![]);
    let err = router
        .select_best()
        .expect_err("empty router must return an error");
    assert!(matches!(err, AudioError::DeviceUnavailable { .. }));
    assert!(router.active_route().is_none());
}

//! M1 acceptance tests for `NullAudioOutput` fallback behavior.

use audio::{AudioOutput, AudioRouter, NullAudioOutput};
use contracts::common::DeviceId;
use contracts::os::{AudioError, AudioOutputKind, AudioRoute, OsEvent};

struct UnavailableOutput(AudioOutputKind);

impl AudioOutput for UnavailableOutput {
    fn route(&self) -> AudioRoute {
        AudioRoute {
            kind: self.0,
            device_id: DeviceId("unavailable".to_owned()),
            label: "Unavailable".to_owned(),
        }
    }

    fn is_available(&self) -> bool {
        false
    }

    fn open(&mut self) -> Result<(), AudioError> {
        Err(AudioError::DeviceUnavailable {
            device_id: DeviceId("unavailable".to_owned()),
            reason: "absent".to_owned(),
        })
    }

    fn set_volume(&mut self, _volume: u8) -> Result<(), AudioError> {
        Err(AudioError::NoHardwareMixer)
    }

    fn set_muted(&mut self, _muted: bool) -> Result<(), AudioError> {
        Err(AudioError::NoHardwareMixer)
    }
}

#[test]
fn null_audio_output_is_always_available_and_accepts_mixer_controls() {
    let mut null = NullAudioOutput::new();
    assert_eq!(null.route().kind, AudioOutputKind::Null);
    assert!(null.is_available());
    assert!(!null.is_open());

    null.open().expect("NullAudioOutput::open should succeed");
    assert!(null.is_open());

    null.set_volume(42).expect("set_volume should succeed");
    assert_eq!(null.volume(), 42);

    null.set_volume(180)
        .expect("set_volume should clamp to 100");
    assert_eq!(null.volume(), 100);

    null.set_muted(true)
        .expect("set_muted(true) should succeed");
    assert!(null.is_muted());

    null.set_muted(false)
        .expect("set_muted(false) should succeed");
    assert!(!null.is_muted());
}

#[test]
fn audio_router_falls_back_to_null_audio_output_when_hardware_unavailable() {
    let mut router = AudioRouter::new(vec![
        Box::new(UnavailableOutput(AudioOutputKind::Hdmi)),
        Box::new(UnavailableOutput(AudioOutputKind::Jack)),
        Box::new(NullAudioOutput::new()),
    ]);
    router.set_volume(55).expect("router caches volume");
    router.set_muted(true).expect("router caches mute");

    let events = router
        .select_best()
        .expect("router should fall back to NullAudioOutput");
    assert_eq!(events.len(), 1);
    assert!(matches!(
        &events[0],
        OsEvent::AudioRouteChanged { route, is_fallback: true }
            if route.kind == AudioOutputKind::Null
    ));
    assert_eq!(
        router.active_route().map(|r| r.kind),
        Some(AudioOutputKind::Null)
    );
}

//! Acceptance contract tests for `ct-kernel-os` (PR 0.5a).
//!
//! Required dependency in `v2/crates/ct-kernel-os/Cargo.toml`:
//! ```toml
//! [dependencies]
//! contracts = { path = "../contracts" }
//! ```
//!
//! Expected public API exported from `ct_kernel_os`:
//! ```ignore
//! use contracts::common::PlaybackGen;
//! use contracts::os::{AudioError, OsEvent};
//!
//! pub fn verify_audio_route_loss_fallback(
//!     lost: &OsEvent,
//!     changed: &OsEvent,
//!     prev_gen: PlaybackGen,
//!     next_gen: PlaybackGen,
//! ) -> Result<(), String>;
//!
//! pub fn verify_hardware_back_event(event: &OsEvent) -> Result<(), String>;
//!
//! pub fn verify_no_hardware_mixer_error(err: &AudioError) -> Result<(), String>;
//! ```

use contracts::common::{DeviceId, KeyCode, PlaybackGen};
use contracts::os::{AudioError, AudioOutputKind, AudioRoute, OsEvent};
use ct_kernel_os::{
    verify_audio_route_loss_fallback, verify_hardware_back_event, verify_no_hardware_mixer_error,
};

fn route_lost(id: &str, reason: &str) -> OsEvent {
    OsEvent::AudioRouteLost {
        device_id: DeviceId(id.to_string()),
        reason: reason.to_string(),
    }
}

fn route_changed(kind: AudioOutputKind, id: &str, label: &str, is_fallback: bool) -> OsEvent {
    OsEvent::AudioRouteChanged {
        route: AudioRoute {
            kind,
            device_id: DeviceId(id.to_string()),
            label: label.to_string(),
        },
        is_fallback,
    }
}

#[test]
fn audio_route_loss_fallback_accepts_distinct_fallback_and_advancing_gen() {
    let lost = route_lost("bt-0", "disconnected");
    let changed = route_changed(AudioOutputKind::Hdmi, "hdmi-0", "HDMI Out", true);

    assert!(
        verify_audio_route_loss_fallback(&lost, &changed, PlaybackGen(1), PlaybackGen(2)).is_ok()
    );
}

#[test]
fn audio_route_loss_fallback_accepts_null_sink_and_equal_gen() {
    let lost = route_lost("hdmi-0", "unplugged");
    let changed = route_changed(AudioOutputKind::Null, "null-0", "Null Sink", true);

    assert!(
        verify_audio_route_loss_fallback(&lost, &changed, PlaybackGen(5), PlaybackGen(5)).is_ok()
    );
}

#[test]
fn audio_route_loss_fallback_rejects_non_fallback_route_change() {
    let lost = route_lost("bt-0", "battery depleted");
    let changed = route_changed(AudioOutputKind::Jack, "jack-0", "Headphones", false);

    assert!(
        verify_audio_route_loss_fallback(&lost, &changed, PlaybackGen(2), PlaybackGen(3)).is_err()
    );
}

#[test]
fn audio_route_loss_fallback_rejects_same_device_id() {
    let lost = route_lost("bt-0", "lost link");
    let changed = route_changed(AudioOutputKind::Bluetooth, "bt-0", "BT Speaker", true);

    assert!(
        verify_audio_route_loss_fallback(&lost, &changed, PlaybackGen(1), PlaybackGen(2)).is_err()
    );
}

#[test]
fn audio_route_loss_fallback_rejects_regressing_playback_gen() {
    let lost = route_lost("bt-0", "lost link");
    let changed = route_changed(AudioOutputKind::Hdmi, "hdmi-0", "HDMI Out", true);

    assert!(
        verify_audio_route_loss_fallback(&lost, &changed, PlaybackGen(4), PlaybackGen(3)).is_err()
    );
}

#[test]
fn audio_route_loss_fallback_rejects_wrong_event_variants() {
    let lost = route_lost("bt-0", "lost link");
    let changed = route_changed(AudioOutputKind::Hdmi, "hdmi-0", "HDMI Out", true);
    let back_key = OsEvent::HardwareKey(KeyCode::Back);

    assert!(
        verify_audio_route_loss_fallback(&back_key, &changed, PlaybackGen(1), PlaybackGen(2))
            .is_err()
    );
    assert!(
        verify_audio_route_loss_fallback(&lost, &back_key, PlaybackGen(1), PlaybackGen(2)).is_err()
    );
}

#[test]
fn hardware_back_event_accepts_only_back_keycode() {
    assert!(verify_hardware_back_event(&OsEvent::HardwareKey(KeyCode::Back)).is_ok());

    assert!(verify_hardware_back_event(&OsEvent::HardwareKey(KeyCode::Home)).is_err());
    assert!(verify_hardware_back_event(&OsEvent::HardwareKey(KeyCode::Select)).is_err());
    assert!(verify_hardware_back_event(&OsEvent::HardwareKey(KeyCode::PlayPause)).is_err());
    assert!(verify_hardware_back_event(&route_lost("bt-0", "lost")).is_err());
    assert!(
        verify_hardware_back_event(&route_changed(AudioOutputKind::Null, "null-0", "Null", true))
            .is_err()
    );
}

#[test]
fn no_hardware_mixer_error_accepts_only_no_hardware_mixer() {
    assert!(verify_no_hardware_mixer_error(&AudioError::NoHardwareMixer).is_ok());

    let unavailable = AudioError::DeviceUnavailable {
        device_id: DeviceId("alsa-0".to_string()),
        reason: "busy".to_string(),
    };
    let stream_failed = AudioError::StreamFailed {
        reason: "xrun".to_string(),
    };

    assert!(verify_no_hardware_mixer_error(&unavailable).is_err());
    assert!(verify_no_hardware_mixer_error(&stream_failed).is_err());
}

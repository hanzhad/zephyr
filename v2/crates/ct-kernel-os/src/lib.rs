//! Contract verification helpers for the kernel/OS boundary.

use contracts::common::{KeyCode, PlaybackGen};
use contracts::os::{AudioError, OsEvent};

/// Verifies that an audio route loss is paired with a distinct fallback route
/// change without regressing the playback generation fence.
pub fn verify_audio_route_loss_fallback(
    lost: &OsEvent,
    changed: &OsEvent,
    prev_gen: PlaybackGen,
    next_gen: PlaybackGen,
) -> Result<(), String> {
    let lost_id = match lost {
        OsEvent::AudioRouteLost { device_id, .. } => device_id,
        other => {
            return Err(format!("expected OsEvent::AudioRouteLost, got {other:?}"));
        }
    };

    let (route, is_fallback) = match changed {
        OsEvent::AudioRouteChanged { route, is_fallback } => (route, *is_fallback),
        other => {
            return Err(format!(
                "expected OsEvent::AudioRouteChanged, got {other:?}"
            ));
        }
    };

    if !is_fallback {
        return Err("expected AudioRouteChanged to set is_fallback = true".to_string());
    }

    if route.device_id == *lost_id {
        return Err(format!(
            "fallback route device_id {:?} must differ from lost device_id {:?}",
            route.device_id, lost_id
        ));
    }

    if next_gen < prev_gen {
        return Err(format!(
            "playback generation regressed from {} to {}",
            prev_gen.0, next_gen.0
        ));
    }

    Ok(())
}

/// Verifies that an OS event is the canonical hardware Back key event.
pub fn verify_hardware_back_event(event: &OsEvent) -> Result<(), String> {
    match event {
        OsEvent::HardwareKey(KeyCode::Back) => Ok(()),
        other => Err(format!(
            "expected OsEvent::HardwareKey(KeyCode::Back), got {other:?}"
        )),
    }
}

/// Verifies that an audio error is `AudioError::NoHardwareMixer`.
pub fn verify_no_hardware_mixer_error(err: &AudioError) -> Result<(), String> {
    match err {
        AudioError::NoHardwareMixer => Ok(()),
        other => Err(format!(
            "expected AudioError::NoHardwareMixer, got {other:?}"
        )),
    }
}

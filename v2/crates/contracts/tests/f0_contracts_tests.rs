//! Wave 0 (`F0`) contract tests for `contracts`.
//!
//! Verifies:
//! - `contracts::display::CompositorMode` (`UiOnly`, `VideoOnly`, `VideoWithOsd`)
//! - `contracts::data::{AssetPixelReadPort, DecodedRgba, AssetControlPort, AssetPrefetchReq, AssetManifestSink}`
//! - `contracts::kernel::PlaybackPhase::Buffering`

use std::collections::HashSet;

use contracts::common::{AssetId, AssetVariant};
use contracts::data::{
    AssetControlPort, AssetManifestSink, AssetPixelReadPort, AssetPrefetchReq, DataError,
    DecodedRgba,
};
use contracts::display::CompositorMode;
use contracts::kernel::PlaybackPhase;

fn assert_send_sync_obj<T: ?Sized + Send + Sync>() {}

fn assert_copy<T: Copy>() {}

#[test]
fn compositor_mode_variants_are_distinct_and_default_to_ui_only() {
    assert_copy::<CompositorMode>();
    assert_eq!(CompositorMode::default(), CompositorMode::UiOnly);

    let variants = [
        CompositorMode::UiOnly,
        CompositorMode::VideoOnly,
        CompositorMode::VideoWithOsd,
    ];
    let set: HashSet<CompositorMode> = variants.into_iter().collect();
    assert_eq!(set.len(), 3);

    for mode in variants {
        match mode {
            CompositorMode::UiOnly => assert_eq!(mode, CompositorMode::UiOnly),
            CompositorMode::VideoOnly => assert_eq!(mode, CompositorMode::VideoOnly),
            CompositorMode::VideoWithOsd => assert_eq!(mode, CompositorMode::VideoWithOsd),
        }
    }
}

#[test]
fn asset_ports_are_sync_send_sync_and_object_safe() {
    assert_send_sync_obj::<dyn AssetPixelReadPort>();
    assert_send_sync_obj::<dyn AssetControlPort>();
    assert_send_sync_obj::<dyn AssetManifestSink>();

    let _register_fn: fn(&dyn AssetManifestSink, &AssetId, AssetVariant, &str) =
        |sink, id, variant, url| AssetManifestSink::register_url(sink, id, variant, url);
    let _prefetch_fn: fn(&dyn AssetControlPort, &[AssetPrefetchReq]) -> Result<(), DataError> =
        |port, reqs| AssetControlPort::prefetch_assets(port, reqs);

    let decoded_slot: Option<DecodedRgba> = None;
    assert!(decoded_slot.is_none());
}

#[test]
fn playback_phase_includes_distinct_buffering_variant() {
    let phases = [
        PlaybackPhase::Idle,
        PlaybackPhase::Resolving,
        PlaybackPhase::Buffering,
        PlaybackPhase::Playing,
        PlaybackPhase::Paused,
        PlaybackPhase::Error,
    ];
    let unique: HashSet<PlaybackPhase> = phases.into_iter().collect();
    assert_eq!(unique.len(), 6);
    assert_ne!(PlaybackPhase::Buffering, PlaybackPhase::Resolving);
    assert_ne!(PlaybackPhase::Buffering, PlaybackPhase::Playing);
    assert_ne!(PlaybackPhase::Buffering, PlaybackPhase::Idle);

    let json = serde_json::to_string(&PlaybackPhase::Buffering).expect("serialize Buffering");
    let decoded: PlaybackPhase = serde_json::from_str(&json).expect("deserialize Buffering");
    assert_eq!(decoded, PlaybackPhase::Buffering);
}

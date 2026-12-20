use tvos_scene::gbm_kms::PageFlipTracker;
use tvos_scene::{GbmKmsDisplaySurface, HeadlessRenderer, SceneError, SceneGraph};

#[test]
fn gbm_kms_surface_reports_structured_error_without_physical_connector() {
    let err = GbmKmsDisplaySurface::open("/nonexistent/dri/card99")
        .err()
        .expect("nonexistent DRM node must fail");
    assert!(
        matches!(err, SceneError::DrmKms { code: -2, .. }),
        "expected open() failure code -2, got {err:?}"
    );

    let err_null = GbmKmsDisplaySurface::open("/dev/null")
        .err()
        .expect("/dev/null has no DRM connectors");
    assert!(
        matches!(err_null, SceneError::DrmKms { code: -3, .. }),
        "expected connector discovery failure code -3, got {err_null:?}"
    );
}

#[test]
fn page_flip_tracker_defers_bo_release_until_flip_event_completes() {
    let mut tracker = PageFlipTracker::new();
    assert!(!tracker.is_pending());
    assert_eq!(tracker.completed_flips(), 0);
    assert_eq!(tracker.active_bo_id(), None);

    // First scanout via drmModeSetCrtc binds BO 1 immediately.
    tracker.set_initial_bo(1);
    assert_eq!(tracker.active_bo_id(), Some(1));
    assert!(!tracker.is_pending());

    // Begin page flip to BO 2: BO 1 must stay active until flip event completes.
    tracker.begin_flip(2).expect("begin flip to BO 2");
    assert!(tracker.is_pending());
    assert_eq!(tracker.active_bo_id(), Some(1));
    assert!(tracker.begin_flip(3).is_err());

    // Flip completion releases previous BO 1 and promotes BO 2.
    assert_eq!(tracker.complete_flip(), Some(1));
    assert!(!tracker.is_pending());
    assert_eq!(tracker.active_bo_id(), Some(2));
    assert_eq!(tracker.completed_flips(), 1);

    // Aborted flip releases pending BO 3 and preserves active BO 2.
    tracker.begin_flip(3).expect("begin flip to BO 3");
    assert_eq!(tracker.abort_flip(), Some(3));
    assert!(!tracker.is_pending());
    assert_eq!(tracker.active_bo_id(), Some(2));
    assert_eq!(tracker.completed_flips(), 1);
}

#[test]
fn renderer_drm_constructor_fails_cleanly_on_invalid_device_and_headless_is_not_drm() {
    let scene = SceneGraph::default();
    let err = HeadlessRenderer::new_drm("/nonexistent/dri/card99", &scene)
        .err()
        .expect("invalid DRM path must fail");
    assert!(
        matches!(err, SceneError::DrmKms { code: -2, .. }),
        "expected DRM open failure code -2, got {err:?}"
    );

    let headless = HeadlessRenderer::new_1080p(&scene).expect("create headless renderer");
    assert!(!headless.is_drm());
}

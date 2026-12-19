use tvos_scene::{GbmKmsDisplaySurface, SceneError};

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

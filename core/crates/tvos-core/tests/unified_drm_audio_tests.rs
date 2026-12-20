use std::path::PathBuf;

use tvos_core::runtime::RuntimeAudioBackend;
use tvos_core::{CoreConfig, CoreRuntime};

#[test]
fn runtime_audio_backend_selects_mock_in_headless_and_wpctl_in_live_mode() {
    let headless_backend = RuntimeAudioBackend::for_mode(true);
    assert!(headless_backend.is_mock());
    assert!(!headless_backend.is_wpctl());

    let live_backend = RuntimeAudioBackend::for_mode(false);
    assert!(live_backend.is_wpctl());
    assert!(!live_backend.is_mock());
}

#[tokio::test]
async fn core_config_wires_drm_device_into_scene_actor() {
    assert!(CoreConfig::default().drm_device.is_none());

    let err = CoreRuntime::new(CoreConfig {
        headless: false,
        drm_device: Some(PathBuf::from("/nonexistent/dri/card99")),
        ..Default::default()
    })
    .await
    .err()
    .expect("invalid --drm device must fail SceneActor initialization");

    assert!(
        err.contains("SceneActor"),
        "expected SceneActor DRM error, got: {err}"
    );
}

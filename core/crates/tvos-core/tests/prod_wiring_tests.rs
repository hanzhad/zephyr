use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tvos_app_sweettv::MockSweetClient;
use tvos_app_youtube::stream_extractor::{InnertubePlayerHttp, StreamExtractError};
use tvos_arbiter::{
    InboundKey, InboundKeyAction, InboundKeyEvent, InboundKeySource, TransitionAction,
};
use tvos_core::runtime::{
    RuntimeDisplayOsExecutor, YouTubeStreamBackend, inbound_key_to_command,
};
use tvos_core::{CoreConfig, CoreRuntime};
use tvos_protocol::{
    CastControlAction, CastOwner, CastReceiverKind, CecControlAction, ChannelSummary,
    ClientCommand, ContentSource, NavigationKey, PlaybackMode, PlayerController, WebAppName,
};
use tvos_server::CoreBackend;

struct FakeYouTubePlayerHttp {
    video_url: String,
}

impl InnertubePlayerHttp for FakeYouTubePlayerHttp {
    fn post_player(&self, _url: &str, body: &Value) -> Result<(u16, Value), StreamExtractError> {
        let vid = body
            .get("videoId")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        Ok((
            200,
            json!({
                "playabilityStatus": { "status": "OK" },
                "videoDetails": {
                    "videoId": vid,
                    "title": "Fake YouTube Video",
                    "lengthSeconds": "180",
                    "isLiveContent": false
                },
                "streamingData": {
                    "formats": [{
                        "url": self.video_url,
                        "mimeType": "video/mp4; codecs=\"avc1.64001f, mp4a.40.2\"",
                        "width": 1280,
                        "height": 720,
                        "bitrate": 1_500_000
                    }]
                }
            }),
        ))
    }
}

#[tokio::test]
async fn stream_resolver_resolves_sweettv_channel_vod_and_youtube_streams() {
    let mock_sweet = Arc::new(MockSweetClient::with_default_fixtures());
    mock_sweet.insert_reply(
        "TvService/OpenStream.json",
        json!({
            "http_stream": {
                "host": { "address": "edge1.sweet.tv" },
                "url": "/live/101/index.m3u8"
            },
            "scheme": "HTTP_HLS",
            "drm_type": "DRM_NONE"
        }),
    );
    mock_sweet.insert_reply(
        "MovieService/GetLink.json",
        json!({
            "http_stream": {
                "host": { "address": "vod1.sweet.tv" },
                "url": "/vod/503/master.m3u8"
            },
            "scheme": "HTTP_HLS",
            "drm_type": "DRM_NONE"
        }),
    );

    let runtime = CoreRuntime::new_with_clients(
        CoreConfig::default(),
        Some(mock_sweet as Arc<dyn tvos_app_sweettv::SweetHttpClient>),
        None,
    )
    .await
    .expect("CoreRuntime::new_with_clients");

    runtime.player_controller().register_channels(vec![ChannelSummary {
        id: "101".to_owned(),
        number: 1,
        title: "Live One".to_owned(),
        logo_uri: String::new(),
        categories: Some(vec!["News".to_owned()]),
        archive_hours: 24,
        favourite: Some(false),
    }]);

    let yt_http = Arc::new(FakeYouTubePlayerHttp {
        video_url: "https://rr1.googlevideo.com/videoplayback?id=yt_test".to_owned(),
    });
    runtime.install_stream_resolver(Some(YouTubeStreamBackend::Http(yt_http)));

    let ch_events = runtime
        .handle_command(ClientCommand::PlayChannel {
            tx_id: 10,
            channel_id: "101".to_owned(),
            start_timestamp_ms: None,
        })
        .await;
    assert!(ch_events.is_empty(), "expected no command error: {ch_events:?}");
    let active_ch = runtime
        .player_controller()
        .active_stream()
        .expect("resolved channel stream");
    assert_eq!(active_ch.stream_url, "https://edge1.sweet.tv/live/101/index.m3u8");
    assert_eq!(runtime.player_controller().snapshot().mode, PlaybackMode::Live);

    let vod_events = runtime
        .handle_command(ClientCommand::PlayContent {
            tx_id: 11,
            source: ContentSource::Vod,
            content_id: "503".to_owned(),
            episode_id: None,
            start_offset_ms: None,
        })
        .await;
    assert!(vod_events.is_empty(), "expected no command error: {vod_events:?}");
    let active_vod = runtime
        .player_controller()
        .active_stream()
        .expect("resolved vod stream");
    assert_eq!(active_vod.stream_url, "https://vod1.sweet.tv/vod/503/master.m3u8");

    let yt_events = runtime
        .handle_command(ClientCommand::PlayContent {
            tx_id: 12,
            source: ContentSource::Youtube,
            content_id: "yt:dQw4w9WgXcQ".to_owned(),
            episode_id: None,
            start_offset_ms: None,
        })
        .await;
    assert!(yt_events.is_empty(), "expected no command error: {yt_events:?}");
    let active_yt = runtime
        .player_controller()
        .active_stream()
        .expect("resolved youtube stream");
    assert_eq!(
        active_yt.stream_url,
        "https://rr1.googlevideo.com/videoplayback?id=yt_test"
    );

    runtime.shutdown().await;
}

#[tokio::test]
async fn scene_actor_exposes_drm_fd_and_invokes_video_frame_render_hook() {
    let runtime = CoreRuntime::new(CoreConfig::default())
        .await
        .expect("CoreRuntime::new");

    assert_eq!(runtime.scene_actor().drm_fd(), None);

    let calls: Arc<Mutex<Vec<(i32, i32, i32)>>> = Arc::new(Mutex::new(Vec::new()));
    let calls_ref = Arc::clone(&calls);
    runtime
        .scene_actor()
        .set_video_frame_hook(Some(Arc::new(move |fbo, w, h| {
            calls_ref.lock().expect("hook log").push((fbo, w, h));
        })));

    let frame = runtime
        .scene_actor()
        .capture_preview(false, 1_700_000_000_000, 100)
        .await;
    assert!(frame.is_some(), "expected preview frame after hook execution");
    {
        let log = calls.lock().expect("hook log");
        assert_eq!(log.as_slice(), &[(0, 1920, 1080)]);
    }

    runtime.scene_actor().set_video_frame_hook(None);
    let _ = runtime
        .scene_actor()
        .capture_preview(false, 1_700_000_000_050, 150)
        .await;
    assert_eq!(
        calls.lock().expect("hook log").len(),
        1,
        "hook must not run after being cleared"
    );

    runtime.shutdown().await;
}

#[tokio::test]
async fn display_os_executor_selects_mode_and_applies_webapp_and_cast_transitions() {
    let headless_exec = RuntimeDisplayOsExecutor::for_mode(true, None, None);
    assert!(headless_exec.is_recording());
    assert!(!headless_exec.is_linux());

    let linux_exec = RuntimeDisplayOsExecutor::for_mode(
        false,
        Some(PathBuf::from("/dev/dri/card0")),
        Some(7),
    );
    assert!(linux_exec.is_linux());
    assert!(!linux_exec.is_recording());

    let runtime = CoreRuntime::new(CoreConfig::default())
        .await
        .expect("CoreRuntime::new");
    assert!(runtime.display_executor().is_recording());

    let launch_events = runtime
        .handle_command(ClientCommand::CastControl {
            tx_id: 21,
            action: CastControlAction::LaunchWebapp,
            app_name: Some(WebAppName::Netflix),
        })
        .await;
    assert!(launch_events.is_empty(), "LaunchWebapp failed: {launch_events:?}");

    let actions_after_webapp = runtime.display_executor().recorded_actions();
    assert!(
        actions_after_webapp
            .iter()
            .any(|a| matches!(a, TransitionAction::ReleaseDrmMaster)),
        "expected ReleaseDrmMaster in {actions_after_webapp:?}"
    );
    assert!(
        actions_after_webapp
            .iter()
            .any(|a| matches!(a, TransitionAction::StartUnit(u) if u.contains("netflix"))),
        "expected StartUnit(netflix) in {actions_after_webapp:?}"
    );

    let return_events = runtime
        .handle_command(ClientCommand::CastControl {
            tx_id: 22,
            action: CastControlAction::ReturnShell,
            app_name: None,
        })
        .await;
    assert!(return_events.is_empty(), "ReturnShell failed: {return_events:?}");
    let actions_after_return = runtime.display_executor().recorded_actions();
    assert!(
        actions_after_return
            .iter()
            .any(|a| matches!(a, TransitionAction::AcquireDrmMaster)),
        "expected AcquireDrmMaster in {actions_after_return:?}"
    );

    let cast_snap = runtime
        .trigger_cast_takeover(CastReceiverKind::Airplay, Some("LivingRoom-iPhone"))
        .expect("trigger_cast_takeover");
    assert_eq!(cast_snap.device_name.as_deref(), Some("LivingRoom-iPhone"));
    let _ = runtime.release_cast_to_shell();

    runtime.shutdown().await;
}

#[tokio::test]
async fn inbound_key_adapter_maps_evdev_and_cec_events_and_dispatches_to_runtime() {
    let ev_press = InboundKeyEvent {
        source: InboundKeySource::Evdev,
        key: InboundKey::Navigation(NavigationKey::Up),
        action: InboundKeyAction::Press,
        raw_code: 103,
    };
    assert_eq!(
        inbound_key_to_command(ev_press),
        Some(ClientCommand::KeyInput {
            key: NavigationKey::Up,
            repeat: false,
        })
    );

    let cec_repeat = InboundKeyEvent {
        source: InboundKeySource::HdmiCec,
        key: InboundKey::FastForward,
        action: InboundKeyAction::Repeat,
        raw_code: 0x49,
    };
    assert_eq!(
        inbound_key_to_command(cec_repeat),
        Some(ClientCommand::KeyInput {
            key: NavigationKey::Next,
            repeat: true,
        })
    );

    let ev_release = InboundKeyEvent {
        source: InboundKeySource::Evdev,
        key: InboundKey::Navigation(NavigationKey::Ok),
        action: InboundKeyAction::Release,
        raw_code: 28,
    };
    assert_eq!(inbound_key_to_command(ev_release), None);

    let non_nav = InboundKeyEvent {
        source: InboundKeySource::HdmiCec,
        key: InboundKey::VolumeUp,
        action: InboundKeyAction::Press,
        raw_code: 0x41,
    };
    assert_eq!(inbound_key_to_command(non_nav), None);

    let runtime = CoreRuntime::new(CoreConfig::default())
        .await
        .expect("CoreRuntime::new");
    assert_eq!(
        runtime.dispatch_inbound_key(ev_press),
        Some(ClientCommand::KeyInput {
            key: NavigationKey::Up,
            repeat: false,
        })
    );
    assert_eq!(
        runtime.dispatch_inbound_key(cec_repeat),
        Some(ClientCommand::KeyInput {
            key: NavigationKey::Next,
            repeat: true,
        })
    );
    assert_eq!(runtime.dispatch_inbound_key(ev_release), None);

    runtime.shutdown().await;
}

#[tokio::test]
async fn cec_standby_and_wake_execute_display_os_transitions() {
    let runtime = CoreRuntime::new(CoreConfig::default())
        .await
        .expect("CoreRuntime::new");

    let standby_err = runtime
        .handle_command(ClientCommand::CecControl {
            tx_id: 31,
            action: CecControlAction::Standby,
        })
        .await;
    assert!(standby_err.is_empty(), "Standby failed: {standby_err:?}");

    let wake_err = runtime
        .handle_command(ClientCommand::CecControl {
            tx_id: 32,
            action: CecControlAction::Wake,
        })
        .await;
    assert!(wake_err.is_empty(), "Wake failed: {wake_err:?}");

    let actions = runtime.display_executor().recorded_actions();
    let standby_idx = actions
        .iter()
        .position(|a| matches!(a, TransitionAction::CecStandby))
        .unwrap_or_else(|| panic!("expected CecStandby in {actions:?}"));
    let wake_idx = actions
        .iter()
        .position(|a| matches!(a, TransitionAction::CecWake))
        .unwrap_or_else(|| panic!("expected CecWake in {actions:?}"));
    assert!(
        standby_idx < wake_idx,
        "expected CecStandby before CecWake in {actions:?}"
    );
    assert!(
        actions.contains(&TransitionAction::KmsDpms(false)),
        "expected KmsDpms(false) in {actions:?}"
    );
    assert!(
        actions.contains(&TransitionAction::KmsDpms(true)),
        "expected KmsDpms(true) in {actions:?}"
    );

    let mock_standby_err = runtime
        .handle_command(ClientCommand::MockSimulateCast {
            owner: CastOwner::Standby,
            app_name: None,
        })
        .await;
    assert!(mock_standby_err.is_empty());
    let mock_wake_err = runtime
        .handle_command(ClientCommand::MockSimulateCast {
            owner: CastOwner::Shell,
            app_name: None,
        })
        .await;
    assert!(mock_wake_err.is_empty());

    let after_mock = runtime.display_executor().recorded_actions();
    let standby_count = after_mock
        .iter()
        .filter(|a| matches!(a, TransitionAction::CecStandby))
        .count();
    let wake_count = after_mock
        .iter()
        .filter(|a| matches!(a, TransitionAction::CecWake))
        .count();
    assert_eq!(standby_count, 2, "expected 2 CecStandby in {after_mock:?}");
    assert_eq!(wake_count, 2, "expected 2 CecWake in {after_mock:?}");

    runtime.shutdown().await;
}

#[tokio::test]
async fn partial_os_transition_failure_still_recovers_on_return_shell_and_wake() {
    let runtime = CoreRuntime::new(CoreConfig::default())
        .await
        .expect("CoreRuntime::new");
    let recorder = runtime
        .display_executor()
        .recording_executor()
        .expect("headless recording executor");
    recorder.fail_on(TransitionAction::P2pPause, "simulated p2p pause failure");

    let launch_err = runtime
        .handle_command(ClientCommand::CastControl {
            tx_id: 41,
            action: CastControlAction::LaunchWebapp,
            app_name: Some(WebAppName::Netflix),
        })
        .await;
    assert!(launch_err.is_empty(), "LaunchWebapp failed: {launch_err:?}");

    let return_err = runtime
        .handle_command(ClientCommand::CastControl {
            tx_id: 42,
            action: CastControlAction::ReturnShell,
            app_name: None,
        })
        .await;
    assert!(return_err.is_empty(), "ReturnShell failed: {return_err:?}");

    let webapp_actions = recorder.actions();
    assert!(
        webapp_actions.contains(&TransitionAction::ReleaseDrmMaster),
        "expected ReleaseDrmMaster in {webapp_actions:?}"
    );
    assert!(
        webapp_actions.contains(&TransitionAction::P2pPause),
        "expected P2pPause attempt in {webapp_actions:?}"
    );
    assert!(
        webapp_actions
            .iter()
            .any(|a| matches!(a, TransitionAction::StopUnit(u) if u.contains("netflix"))),
        "expected StopUnit(netflix) on ReturnShell in {webapp_actions:?}"
    );
    assert!(
        webapp_actions.contains(&TransitionAction::AcquireDrmMaster),
        "expected AcquireDrmMaster on ReturnShell after P2pPause failure in {webapp_actions:?}"
    );

    recorder.clear();

    let standby_err = runtime
        .handle_command(ClientCommand::CecControl {
            tx_id: 43,
            action: CecControlAction::Standby,
        })
        .await;
    assert!(standby_err.is_empty(), "Standby failed: {standby_err:?}");

    let wake_err = runtime
        .handle_command(ClientCommand::CecControl {
            tx_id: 44,
            action: CecControlAction::Wake,
        })
        .await;
    assert!(wake_err.is_empty(), "Wake failed: {wake_err:?}");

    let cec_actions = recorder.actions();
    assert!(
        cec_actions.contains(&TransitionAction::CecStandby),
        "expected CecStandby in {cec_actions:?}"
    );
    assert!(
        cec_actions.contains(&TransitionAction::KmsDpms(true)),
        "expected KmsDpms(true) on Wake after P2pPause failure in {cec_actions:?}"
    );
    assert!(
        cec_actions.contains(&TransitionAction::CecWake),
        "expected CecWake on Wake after P2pPause failure in {cec_actions:?}"
    );
    assert!(
        cec_actions.contains(&TransitionAction::AcquireDrmMaster),
        "expected AcquireDrmMaster on Wake after P2pPause failure in {cec_actions:?}"
    );

    runtime.shutdown().await;
}


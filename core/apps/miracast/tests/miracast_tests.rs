use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use tvos_app_miracast::MiracastService;
use tvos_arbiter::DisplayStateMachine;
use tvos_cast::{CastManagerConfig, CastReceiverManager};
use tvos_protocol::{CastOwner, CoreEvent};

#[test]
fn miracast_service_m1_m7_connect_emits_cast_state_and_teardown_returns_shell() {
    let arbiter = Arc::new(DisplayStateMachine::new());
    let cast_mgr = Arc::new(CastReceiverManager::new(CastManagerConfig::default()));
    let svc = MiracastService::with_cast_bridge(
        Arc::clone(&arbiter) as Arc<dyn tvos_app_miracast::DisplayArbitrator>,
        Arc::clone(&cast_mgr) as Arc<dyn tvos_app_miracast::CastBridge>,
        19000,
    );

    let event_count = Arc::new(AtomicUsize::new(0));
    let event_count_cb = Arc::clone(&event_count);
    svc.set_event_callback(Arc::new(move |ev| {
        if matches!(ev, CoreEvent::CastState { .. }) {
            event_count_cb.fetch_add(1, Ordering::SeqCst);
        }
    }));

    assert_eq!(svc.current_cast_state().owner, CastOwner::Shell);
    assert!(svc.is_p2p_allowed(false, false));

    // Drive two consecutive Miracast RTSP M1 -> M7 -> teardown cycles
    for cycle in 0..2 {
        svc.feed_rtsp(b"OPTIONS * RTSP/1.0\r\nCSeq: 1\r\nRequire: org.wfa.wfd1.0\r\n\r\n")
            .unwrap();
        let m3_body = "wfd_video_formats\r\nwfd_client_rtp_ports\r\nmicrosoft_max_bitrate\r\n";
        let m3_req = format!(
            "GET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 2\r\nContent-Length: {}\r\n\r\n{}",
            m3_body.len(),
            m3_body
        );
        svc.feed_rtsp(m3_req.as_bytes()).unwrap();

        let m4_m5 = concat!(
            "wfd_presentation_URL: rtsp://192.168.1.50/wfd1.0/streamid=0 none\r\n",
            "wfd_video_formats: 00 00 01 10 00000100 00000000 00000000 00 0000 0000 00 none none\r\n",
            "wfd_trigger_method: SETUP\r\n"
        );
        let m4_req = format!(
            "SET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 3\r\nContent-Length: {}\r\n\r\n{}",
            m4_m5.len(),
            m4_m5
        );
        svc.feed_rtsp(m4_req.as_bytes()).unwrap();
        svc.feed_rtsp(b"RTSP/1.0 200 OK\r\nCSeq: 2\r\nSession: 7F3A9C21;timeout=30\r\n\r\n")
            .unwrap();

        let m7 = svc.feed_rtsp(b"RTSP/1.0 200 OK\r\nCSeq: 3\r\n\r\n").unwrap();
        assert!(m7.is_playing, "cycle {cycle} must reach playing");
        assert_eq!(m7.events.len(), 1);
        match &m7.events[0] {
            CoreEvent::CastState { cast } => assert_eq!(cast.owner, CastOwner::Miracast),
            other => panic!("expected CastState, got {other:?}"),
        }
        assert_eq!(svc.current_cast_state().owner, CastOwner::Miracast);
        assert!(!svc.is_p2p_allowed(false, false));

        // Teardown returns to Shell and emits CAST_STATE { owner: "shell" }
        let td_events = svc.teardown().unwrap();
        assert_eq!(td_events.len(), 1);
        match &td_events[0] {
            CoreEvent::CastState { cast } => assert_eq!(cast.owner, CastOwner::Shell),
            other => panic!("expected CastState, got {other:?}"),
        }
        assert_eq!(svc.current_cast_state().owner, CastOwner::Shell);
        assert!(!svc.is_playing());
        assert!(svc.is_p2p_allowed(false, false));
    }
    assert_eq!(event_count.load(Ordering::SeqCst), 4);
}

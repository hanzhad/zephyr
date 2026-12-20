use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Notify;

use tvos_cast::{
    AirplayMdnsConfig, AirplayReceiver, CastBridge, CastDecoderSink, CastManagerConfig,
    CastMediaStream, CastReceiverKind, CastReceiverManager, MiracastReceiver, WpaP2pEvent,
    WpaP2pGoConfig, build_airplay_mdns_records, build_wpa_cli_p2p_go_commands,
    parse_wpa_p2p_event, spawn_airplay_listener, spawn_miracast_rtsp_listener,
};
use tvos_protocol::CastOwner;

#[derive(Default)]
struct RecordingSink {
    started: Mutex<Vec<CastMediaStream>>,
    stopped: Mutex<Vec<CastReceiverKind>>,
    packets: Mutex<Vec<(CastReceiverKind, Vec<u8>)>>,
    started_notify: Notify,
    stopped_notify: Notify,
}

impl RecordingSink {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn started_streams(&self) -> Vec<CastMediaStream> {
        self.started.lock().unwrap().clone()
    }

    fn stopped_kinds(&self) -> Vec<CastReceiverKind> {
        self.stopped.lock().unwrap().clone()
    }
}

impl CastDecoderSink for RecordingSink {
    fn on_stream_started(&self, stream: CastMediaStream) {
        self.started.lock().unwrap().push(stream);
        self.started_notify.notify_waiters();
    }

    fn on_media_packet(&self, kind: CastReceiverKind, data: &[u8]) {
        self.packets.lock().unwrap().push((kind, data.to_vec()));
    }

    fn on_stream_stopped(&self, kind: CastReceiverKind) {
        self.stopped.lock().unwrap().push(kind);
        self.stopped_notify.notify_waiters();
    }
}

async fn read_rtsp_chunk(stream: &mut TcpStream) -> String {
    let mut buf = vec![0u8; 4096];
    let n = tokio::time::timeout(std::time::Duration::from_secs(2), stream.read(&mut buf))
        .await
        .expect("timed out reading RTSP response")
        .expect("read failed");
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

fn sample_mdns_config(pin_required: bool) -> AirplayMdnsConfig {
    AirplayMdnsConfig {
        device_name: "Zephyr TV".to_owned(),
        device_id: "AA:BB:CC:DD:EE:FF".to_owned(),
        model: "AppleTV3,2".to_owned(),
        airplay_port: 7000,
        raop_port: 5000,
        pin_required,
    }
}

#[test]
fn airplay_mdns_txt_records_include_airplay_and_raop_fields() {
    let (airplay, raop) = build_airplay_mdns_records(&sample_mdns_config(true));

    assert_eq!(airplay.service_type, "_airplay._tcp");
    assert_eq!(airplay.instance_name, "Zephyr TV");
    assert_eq!(airplay.port, 7000);
    assert!(airplay.txt.contains(&("deviceid".into(), "AA:BB:CC:DD:EE:FF".into())));
    assert!(airplay.txt.contains(&("model".into(), "AppleTV3,2".into())));
    assert!(airplay.txt.contains(&("pw".into(), "true".into())));
    assert!(airplay.txt.iter().any(|(k, _)| k == "features"));
    assert!(airplay.txt.iter().any(|(k, _)| k == "srcvers"));

    assert_eq!(raop.service_type, "_raop._tcp");
    assert_eq!(raop.instance_name, "AABBCCDDEEFF@Zephyr TV");
    assert_eq!(raop.port, 5000);
    assert!(raop.txt.contains(&("txtvers".into(), "1".into())));
    assert!(raop.txt.contains(&("ch".into(), "2".into())));
    assert!(raop.txt.contains(&("sr".into(), "44100".into())));
    assert!(raop.txt.contains(&("tp".into(), "UDP".into())));
    assert!(raop.txt.contains(&("pw".into(), "true".into())));

    let wire = airplay.encode_txt_wire();
    assert!(!wire.is_empty());
    let first_len = wire[0] as usize;
    assert!(first_len > 0 && wire.len() > first_len);
    let first_entry = std::str::from_utf8(&wire[1..=first_len]).unwrap();
    assert!(first_entry.contains('='));

    let (no_pin_ap, no_pin_raop) = build_airplay_mdns_records(&sample_mdns_config(false));
    assert!(no_pin_ap.txt.contains(&("pw".into(), "false".into())));
    assert!(no_pin_raop.txt.contains(&("pw".into(), "false".into())));
}

#[tokio::test]
async fn airplay_loopback_tcp_rtsp_handshake_and_decoder_sink() {
    let receiver = Arc::new(Mutex::new(AirplayReceiver::new(42, true)));
    let pin = receiver.lock().unwrap().pin();
    let sink = RecordingSink::new();
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();

    let handle = spawn_airplay_listener(
        bind,
        Arc::clone(&receiver),
        sample_mdns_config(true),
        Some(sink.clone()),
    )
    .await
    .expect("spawn airplay listener");

    let mut client = TcpStream::connect(handle.local_addr())
        .await
        .expect("connect to airplay listener");

    client
        .write_all(b"GET /info HTTP/1.1\r\nCSeq: 1\r\n\r\n")
        .await
        .unwrap();
    let info_resp = read_rtsp_chunk(&mut client).await;
    assert!(info_resp.contains("200 OK"), "unexpected /info: {info_resp}");
    assert!(info_resp.contains("AA:BB:CC:DD:EE:FF"));
    assert!(info_resp.contains("AppleTV3,2"));

    client
        .write_all(b"POST /pair-setup RTSP/1.0\r\nCSeq: 2\r\nContent-Length: 4\r\n\r\n9999")
        .await
        .unwrap();
    let bad_pin = read_rtsp_chunk(&mut client).await;
    assert!(bad_pin.contains("403 Forbidden"), "expected 403: {bad_pin}");

    let good_pair = format!(
        "POST /pair-setup RTSP/1.0\r\nCSeq: 3\r\nContent-Length: 4\r\n\r\n{pin}"
    );
    client.write_all(good_pair.as_bytes()).await.unwrap();
    let ok_pair = read_rtsp_chunk(&mut client).await;
    assert!(ok_pair.contains("200 OK"), "expected 200 on pair-setup: {ok_pair}");

    client
        .write_all(b"POST /pair-verify RTSP/1.0\r\nCSeq: 4\r\n\r\n")
        .await
        .unwrap();
    let ok_verify = read_rtsp_chunk(&mut client).await;
    assert!(ok_verify.contains("200 OK"), "expected 200 on pair-verify: {ok_verify}");

    client
        .write_all(
            b"SETUP rtsp://127.0.0.1/stream RTSP/1.0\r\nCSeq: 5\r\nTransport: RTP/AVP/TCP;unicast;mode=record;video\r\n\r\n",
        )
        .await
        .unwrap();
    let setup_resp = read_rtsp_chunk(&mut client).await;
    assert!(setup_resp.contains("200 OK"), "expected 200 on SETUP: {setup_resp}");
    assert!(setup_resp.contains("Transport:"));

    client
        .write_all(b"RECORD rtsp://127.0.0.1/stream RTSP/1.0\r\nCSeq: 6\r\n\r\n")
        .await
        .unwrap();
    let record_resp = read_rtsp_chunk(&mut client).await;
    assert!(record_resp.contains("200 OK"), "expected 200 on RECORD: {record_resp}");

    let started = sink.started_streams();
    assert_eq!(started.len(), 1);
    assert!(matches!(
        started[0],
        CastMediaStream::AirplayMirroring { video_port } if video_port > 0
    ));

    client
        .write_all(b"TEARDOWN rtsp://127.0.0.1/stream RTSP/1.0\r\nCSeq: 7\r\n\r\n")
        .await
        .unwrap();
    let td_resp = read_rtsp_chunk(&mut client).await;
    assert!(td_resp.contains("200 OK"), "expected 200 on TEARDOWN: {td_resp}");
    assert!(sink.stopped_kinds().contains(&CastReceiverKind::Airplay));

    handle.stop().await;
}

#[test]
fn miracast_wpa_cli_p2p_go_commands_and_event_parser() {
    let cfg = WpaP2pGoConfig {
        interface: "p2p-dev-wlan0".to_owned(),
        device_name: "Zephyr-TV".to_owned(),
        go_intent: 15,
        rtsp_port: 7236,
        wfd_subelems_hex: String::new(),
    };
    let cmds = build_wpa_cli_p2p_go_commands(&cfg);
    assert!(cmds.len() >= 5);
    assert!(cmds.iter().all(|c| c[0] == "wpa_cli" && c[1] == "-i" && c[2] == "p2p-dev-wlan0"));
    assert!(cmds.iter().any(|c| c.ends_with(&["wifi_display".to_owned(), "1".to_owned()])));
    assert!(cmds.iter().any(|c| c.contains(&"WFD_SUBELEM_SET".to_owned())));
    assert!(cmds.iter().any(|c| c.contains(&"P2P_GROUP_ADD".to_owned())));
    assert!(cmds.iter().any(|c| c.contains(&"WPS_PBC".to_owned())));

    let started = parse_wpa_p2p_event(
        "P2P-GROUP-STARTED p2p-wlan0-0 GO ssid=\"DIRECT-ab-Zephyr\" freq=2437 go_dev_addr=aa:bb:cc:dd:ee:ff",
    );
    assert_eq!(
        started,
        Some(WpaP2pEvent::GroupStarted {
            interface: "p2p-wlan0-0".to_owned(),
            role: "GO".to_owned(),
            ssid: "DIRECT-ab-Zephyr".to_owned(),
            go_dev_addr: "aa:bb:cc:dd:ee:ff".to_owned(),
        })
    );

    assert_eq!(
        parse_wpa_p2p_event("P2P-GROUP-REMOVED p2p-wlan0-0 GO reason=REQUESTED"),
        Some(WpaP2pEvent::GroupRemoved {
            interface: "p2p-wlan0-0".to_owned(),
            reason: "REQUESTED".to_owned(),
        })
    );
    assert_eq!(
        parse_wpa_p2p_event("AP-STA-CONNECTED 11:22:33:44:55:66"),
        Some(WpaP2pEvent::PeerConnected {
            peer_mac: "11:22:33:44:55:66".to_owned(),
        })
    );
    assert_eq!(
        parse_wpa_p2p_event("AP-STA-DISCONNECTED 11:22:33:44:55:66"),
        Some(WpaP2pEvent::PeerDisconnected {
            peer_mac: "11:22:33:44:55:66".to_owned(),
        })
    );
    assert_eq!(parse_wpa_p2p_event("CTRL-EVENT-SCAN-RESULTS"), None);
}

#[tokio::test]
async fn miracast_loopback_tcp_wfd_m1_to_m7_and_teardown_decoder_sink() {
    let rtp_port = 19123u16;
    let receiver = Arc::new(Mutex::new(MiracastReceiver::new(rtp_port)));
    let sink = RecordingSink::new();
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();

    let handle = spawn_miracast_rtsp_listener(bind, Arc::clone(&receiver), Some(sink.clone()))
        .await
        .expect("spawn miracast listener");
    assert_eq!(handle.rtp_port(), rtp_port);

    let mut source = TcpStream::connect(handle.local_addr())
        .await
        .expect("connect to miracast listener");

    // M1: Source -> Sink OPTIONS
    source
        .write_all(b"OPTIONS * RTSP/1.0\r\nCSeq: 1\r\nRequire: org.wfa.wfd1.0\r\n\r\n")
        .await
        .unwrap();
    let m1_m2 = read_rtsp_chunk(&mut source).await;
    assert!(m1_m2.contains("200 OK"), "M1 response missing 200 OK: {m1_m2}");
    assert!(m1_m2.contains("OPTIONS * RTSP/1.0"), "M2 request missing: {m1_m2}");

    // M2 reply: Source -> Sink 200 OK
    source
        .write_all(
            b"RTSP/1.0 200 OK\r\nCSeq: 1\r\nPublic: org.wfa.wfd1.0, GET_PARAMETER, SET_PARAMETER, SETUP, PLAY, TEARDOWN\r\n\r\n",
        )
        .await
        .unwrap();

    // M3: Source -> Sink GET_PARAMETER
    let m3_body = "wfd_client_rtp_ports\r\nwfd_video_formats\r\n";
    let m3_req = format!(
        "GET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 2\r\nContent-Type: text/parameters\r\nContent-Length: {}\r\n\r\n{}",
        m3_body.len(),
        m3_body
    );
    source.write_all(m3_req.as_bytes()).await.unwrap();
    let m3_resp = read_rtsp_chunk(&mut source).await;
    assert!(m3_resp.contains("200 OK"), "M3 response failed: {m3_resp}");
    assert!(m3_resp.contains("19123"), "M3 missing rtp port: {m3_resp}");

    // M4: Source -> Sink SET_PARAMETER presentation URL
    let m4_body = "wfd_presentation_url: rtsp://127.0.0.1/wfd1.0/streamid=0 none\r\n";
    let m4_req = format!(
        "SET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 3\r\nContent-Type: text/parameters\r\nContent-Length: {}\r\n\r\n{}",
        m4_body.len(),
        m4_body
    );
    source.write_all(m4_req.as_bytes()).await.unwrap();
    let m4_resp = read_rtsp_chunk(&mut source).await;
    assert!(m4_resp.contains("200 OK"), "M4 response failed: {m4_resp}");

    // M5: Source -> Sink SET_PARAMETER trigger SETUP -> Sink sends M6 SETUP
    let m5_body = "wfd_trigger_method: SETUP\r\n";
    let m5_req = format!(
        "SET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 4\r\nContent-Type: text/parameters\r\nContent-Length: {}\r\n\r\n{}",
        m5_body.len(),
        m5_body
    );
    source.write_all(m5_req.as_bytes()).await.unwrap();
    let m5_m6 = read_rtsp_chunk(&mut source).await;
    assert!(m5_m6.contains("200 OK"), "M5 response failed: {m5_m6}");
    assert!(m5_m6.contains("SETUP rtsp://127.0.0.1/wfd1.0/streamid=0"), "M6 missing: {m5_m6}");
    assert!(m5_m6.contains("client_port=19123"), "M6 missing client_port: {m5_m6}");

    // M6 reply -> Sink sends M7 PLAY
    source
        .write_all(b"RTSP/1.0 200 OK\r\nCSeq: 2\r\nSession: 424242;timeout=60\r\n\r\n")
        .await
        .unwrap();
    let m7_req = read_rtsp_chunk(&mut source).await;
    assert!(m7_req.contains("PLAY rtsp://127.0.0.1/wfd1.0/streamid=0"), "M7 PLAY missing: {m7_req}");
    assert!(m7_req.contains("Session: 424242"), "M7 Session missing: {m7_req}");

    // M7 reply -> Sink transitions to playing and notifies decoder sink
    let started_wait = sink.started_notify.notified();
    source
        .write_all(b"RTSP/1.0 200 OK\r\nCSeq: 3\r\nSession: 424242\r\n\r\n")
        .await
        .unwrap();
    if sink.started_streams().is_empty() {
        tokio::time::timeout(std::time::Duration::from_secs(2), started_wait)
            .await
            .expect("timed out waiting for Miracast decoder sink start");
    }
    assert_eq!(
        sink.started_streams(),
        vec![CastMediaStream::MiracastMpegTs { rtp_port }]
    );

    // TEARDOWN
    let stopped_wait = sink.stopped_notify.notified();
    source
        .write_all(
            b"TEARDOWN rtsp://127.0.0.1/wfd1.0/streamid=0 RTSP/1.0\r\nCSeq: 5\r\nSession: 424242\r\n\r\n",
        )
        .await
        .unwrap();
    let td_resp = read_rtsp_chunk(&mut source).await;
    assert!(td_resp.contains("200 OK"), "TEARDOWN failed: {td_resp}");
    if !sink.stopped_kinds().contains(&CastReceiverKind::Miracast) {
        tokio::time::timeout(std::time::Duration::from_secs(2), stopped_wait)
            .await
            .expect("timed out waiting for Miracast decoder sink stop");
    }
    assert!(sink.stopped_kinds().contains(&CastReceiverKind::Miracast));

    handle.stop().await;
}

#[tokio::test]
async fn manager_transport_lifecycle_and_owner_switch_preemption() {
    let mgr = CastReceiverManager::new(CastManagerConfig::default());
    let sink = RecordingSink::new();
    mgr.set_decoder_sink(sink.clone());

    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let ap_addr = mgr
        .start_airplay_transport(bind, sample_mdns_config(false))
        .await
        .expect("start airplay transport");
    assert_eq!(mgr.active_receiver(), Some(CastReceiverKind::Airplay));
    assert_eq!(mgr.active_transport_addr(), Some(ap_addr));
    assert_eq!(mgr.cast_state().owner, CastOwner::Airplay);

    let mut ap_client = TcpStream::connect(ap_addr).await.expect("connect airplay");
    ap_client
        .write_all(b"GET /info HTTP/1.1\r\nCSeq: 1\r\n\r\n")
        .await
        .unwrap();
    let info = read_rtsp_chunk(&mut ap_client).await;
    assert!(info.contains("200 OK"));
    drop(ap_client);

    // Preempt AirPlay by starting Miracast transport
    let mira_addr = mgr
        .start_miracast_transport(bind)
        .await
        .expect("preempt with miracast transport");
    assert_eq!(mgr.active_receiver(), Some(CastReceiverKind::Miracast));
    assert_eq!(mgr.active_transport_addr(), Some(mira_addr));
    assert_eq!(mgr.cast_state().owner, CastOwner::Miracast);
    assert!(sink.stopped_kinds().contains(&CastReceiverKind::Airplay));

    let mut mira_client = TcpStream::connect(mira_addr).await.expect("connect miracast");
    mira_client
        .write_all(b"OPTIONS * RTSP/1.0\r\nCSeq: 1\r\nRequire: org.wfa.wfd1.0\r\n\r\n")
        .await
        .unwrap();
    let m1 = read_rtsp_chunk(&mut mira_client).await;
    assert!(m1.contains("200 OK"));
    drop(mira_client);

    let stopped = mgr
        .stop_receiver(CastReceiverKind::Miracast)
        .expect("stop miracast");
    assert_eq!(stopped.owner, CastOwner::Shell);
    assert_eq!(mgr.active_receiver(), None);
    assert_eq!(mgr.active_transport_addr(), None);
    assert!(sink.stopped_kinds().contains(&CastReceiverKind::Miracast));
}

#[tokio::test]
async fn failed_miracast_bind_after_airplay_resets_manager_state_to_shell() {
    let mgr = CastReceiverManager::new(CastManagerConfig::default());
    let sink = RecordingSink::new();
    mgr.set_decoder_sink(sink.clone());
    let states = Arc::new(Mutex::new(Vec::<CastOwner>::new()));
    let states_cb = Arc::clone(&states);
    mgr.set_state_callback(Arc::new(move |snap| {
        states_cb.lock().unwrap().push(snap.owner);
    }));

    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    mgr.start_airplay_transport(bind, sample_mdns_config(false))
        .await
        .expect("start airplay transport");
    assert_eq!(mgr.cast_state().owner, CastOwner::Airplay);

    let occupied = tokio::net::TcpListener::bind(bind).await.unwrap();
    let occupied_addr = occupied.local_addr().unwrap();

    let err = mgr.start_miracast_transport(occupied_addr).await;
    assert!(err.is_err(), "expected bind failure on occupied port");
    assert!(mgr.active_receiver().is_none());
    assert_eq!(mgr.cast_state().owner, CastOwner::Shell);
    assert_eq!(states.lock().unwrap().last().copied(), Some(CastOwner::Shell));
    assert!(sink.stopped_kinds().contains(&CastReceiverKind::Airplay));
    drop(occupied);
}

#[tokio::test]
async fn stopping_airplay_aborts_active_client_connection_tasks() {
    let receiver = Arc::new(Mutex::new(AirplayReceiver::new(42, false)));
    let sink = RecordingSink::new();
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();

    let handle = spawn_airplay_listener(
        bind,
        Arc::clone(&receiver),
        sample_mdns_config(false),
        Some(sink.clone()),
    )
    .await
    .expect("spawn airplay listener");

    let mut client = TcpStream::connect(handle.local_addr())
        .await
        .expect("connect to airplay listener");
    client
        .write_all(b"GET /info HTTP/1.1\r\nCSeq: 1\r\n\r\n")
        .await
        .unwrap();
    let info_resp = read_rtsp_chunk(&mut client).await;
    assert!(info_resp.contains("200 OK"));

    handle.stop().await;

    let _ = client
        .write_all(
            b"SETUP rtsp://127.0.0.1/stream RTSP/1.0\r\nCSeq: 2\r\nTransport: RTP/AVP/TCP;unicast;mode=record;video\r\n\r\nRECORD rtsp://127.0.0.1/stream RTSP/1.0\r\nCSeq: 3\r\n\r\n",
        )
        .await;
    let mut eof_buf = [0u8; 64];
    let read_res = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        client.read(&mut eof_buf),
    )
    .await
    .expect("client read should finish promptly after server stop");
    assert!(matches!(read_res, Ok(0) | Err(_)));
    assert!(sink.started_streams().is_empty());
}

#[tokio::test]
async fn airplay_set_parameter_during_recording_notifies_stream_started_once() {
    let receiver = Arc::new(Mutex::new(AirplayReceiver::new(42, false)));
    let sink = RecordingSink::new();
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();

    let handle = spawn_airplay_listener(
        bind,
        Arc::clone(&receiver),
        sample_mdns_config(false),
        Some(sink.clone()),
    )
    .await
    .expect("spawn airplay listener");

    let mut client = TcpStream::connect(handle.local_addr())
        .await
        .expect("connect to airplay listener");

    client
        .write_all(
            b"SETUP rtsp://127.0.0.1/stream RTSP/1.0\r\nCSeq: 1\r\nTransport: RTP/AVP/TCP;unicast;mode=record;video\r\n\r\n",
        )
        .await
        .unwrap();
    let setup_resp = read_rtsp_chunk(&mut client).await;
    assert!(setup_resp.contains("200 OK"));

    client
        .write_all(b"RECORD rtsp://127.0.0.1/stream RTSP/1.0\r\nCSeq: 2\r\n\r\n")
        .await
        .unwrap();
    let record_resp = read_rtsp_chunk(&mut client).await;
    assert!(record_resp.contains("200 OK"));

    let vol_body = "volume: -10.0\r\n";
    let set_param = format!(
        "SET_PARAMETER rtsp://127.0.0.1/stream RTSP/1.0\r\nCSeq: 3\r\nContent-Type: text/parameters\r\nContent-Length: {}\r\n\r\n{}",
        vol_body.len(),
        vol_body
    );
    client.write_all(set_param.as_bytes()).await.unwrap();
    let param_resp = read_rtsp_chunk(&mut client).await;
    assert!(param_resp.contains("200 OK"));
    assert_eq!(sink.started_streams().len(), 1);

    client
        .write_all(b"TEARDOWN rtsp://127.0.0.1/stream RTSP/1.0\r\nCSeq: 4\r\n\r\n")
        .await
        .unwrap();
    let td_resp = read_rtsp_chunk(&mut client).await;
    assert!(td_resp.contains("200 OK"));
    assert_eq!(sink.started_streams().len(), 1);

    handle.stop().await;
}

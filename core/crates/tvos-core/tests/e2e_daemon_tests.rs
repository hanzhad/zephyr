use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tvos_core::{CoreConfig, CoreRuntime};
use tvos_plugins::{HandoffRequest, PluginQuery, ZeroUiMode};
use tvos_protocol::{
    AbrCap, CastOwner, CastReceiverKind, CommandErrorCode, CoreEvent, DisplayArbitrator,
    PlaybackMode, PlayerController, SourceApp, TouchDeltaFrame, TvOsHostEvent,
    contains_secret_pattern, decode_preview_frame, encode_touch_delta,
};
use tvos_server::{ServerConfig, start_server};

fn client_dir() -> PathBuf {
    std::env::var_os("ZEPHYR_CLIENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../client"))
}

fn optional_tv_shell_path() -> Option<PathBuf> {
    let p = client_dir().join("apps/tv-shell/dist/tv-shell.js");
    p.exists().then_some(p)
}

fn remote_dist_dir(fallback_root: &std::path::Path) -> PathBuf {
    let repo_dist = client_dir().join("apps/phone-remote/dist");
    if repo_dist.exists() {
        return repo_dist;
    }
    let fixture = fallback_root.join("phone-remote-dist-fixture");
    std::fs::create_dir_all(&fixture).expect("create phone-remote fixture dir");
    std::fs::write(
        fixture.join("index.html"),
        b"<!doctype html><html><body>Phone Remote Fixture</body></html>",
    )
    .expect("write phone-remote fixture index.html");
    std::fs::write(
        fixture.join("sw.js"),
        b"self.addEventListener('fetch', () => {});",
    )
    .expect("write phone-remote fixture sw.js");
    fixture
}

fn parse_jpeg_dimensions(jpeg: &[u8]) -> Option<(u16, u16)> {
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 3 < jpeg.len() {
        if jpeg[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < jpeg.len() && jpeg[i] == 0xFF {
            i += 1;
        }
        if i >= jpeg.len() {
            break;
        }
        let marker = jpeg[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x00 || (0xD0..=0xD8).contains(&marker) || marker == 0x01 {
            continue;
        }
        if i + 2 > jpeg.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([jpeg[i], jpeg[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > jpeg.len() {
            break;
        }
        if matches!(marker, 0xC0..=0xC2) && seg_len >= 7 {
            let height = u16::from_be_bytes([jpeg[i + 3], jpeg[i + 4]]);
            let width = u16::from_be_bytes([jpeg[i + 5], jpeg[i + 6]]);
            return Some((width, height));
        }
        i += seg_len;
    }
    None
}

async fn http_get(addr: SocketAddr, path: &str) -> (u16, Vec<(String, String)>, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).await.expect("connect tcp");
    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await.expect("write req");
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.expect("read resp");

    let split_idx = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("http header separator");
    let head = String::from_utf8_lossy(&buf[..split_idx]);
    let body = buf[split_idx + 4..].to_vec();

    let mut lines = head.lines();
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("numeric status");

    let headers = lines
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        })
        .collect();

    (status, headers, body)
}

fn header_val<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

async fn next_matching_event<S, F>(ws: &mut S, mut pred: F) -> TvOsHostEvent
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>>
        + Unpin,
    F: FnMut(&TvOsHostEvent) -> bool,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let msg = tokio::time::timeout_at(deadline, ws.next())
            .await
            .expect("timeout waiting matching WS event")
            .expect("WS stream ended")
            .expect("WS message ok");
        if let Message::Text(txt) = msg
            && let Ok(ev) = serde_json::from_str::<TvOsHostEvent>(&txt)
            && pred(&ev)
        {
            return ev;
        }
    }
}

#[tokio::test]
async fn live_daemon_real_tv_shell_and_phone_remote_ws_e2e() {
    let data_dir = std::env::temp_dir().join(format!("tvos-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    let dist_dir = remote_dist_dir(&data_dir);

    let runtime = CoreRuntime::new(CoreConfig {
        headless: true,
        data_dir: Some(data_dir.clone()),
        ram_cap_mb: 45,
        tv_shell_path: optional_tv_shell_path(),
        ..Default::default()
    })
    .await
    .expect("boot CoreRuntime");

    let srv = start_server(
        Arc::clone(&runtime) as Arc<dyn tvos_server::CoreBackend>,
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            remote_dist: Some(dist_dir),
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
    )
    .await
    .expect("start server");

    let addr = srv.local_addr();
    let ws_url = format!("ws://{addr}/ws");
    let (mut ws, _) = connect_async(&ws_url).await.expect("connect WS");

    // 1. Verify initial handshake events: WELCOME, SYSTEM_STATE, CAST_STATE, QUICK_RESUME_LIST, ONBOARDING_STATE, EPG_SLICE
    let mut got_welcome = false;
    let mut got_system = false;
    let mut got_cast = false;
    let mut got_quick_resume = false;
    let mut got_onboarding = false;
    let mut epg_count = 0usize;

    for _ in 0..17 {
        let msg = tokio::time::timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("initial event timeout")
            .unwrap()
            .unwrap();
        let ev: CoreEvent = serde_json::from_str(&msg.into_text().unwrap()).unwrap();
        match ev {
            CoreEvent::Welcome {
                protocol_version,
                channels,
                ..
            } => {
                assert_eq!(protocol_version, 1);
                assert!(channels.iter().any(|c| c.id == "ch_stb"));
                got_welcome = true;
            }
            CoreEvent::SystemState { .. } => got_system = true,
            CoreEvent::CastState { cast } => {
                assert_eq!(cast.owner, CastOwner::Shell);
                got_cast = true;
            }
            CoreEvent::QuickResumeList { .. } => got_quick_resume = true,
            CoreEvent::OnboardingState { .. } => got_onboarding = true,
            CoreEvent::EpgSlice { programs, .. } => {
                assert!(!programs.is_empty());
                epg_count += 1;
            }
            other => panic!("unexpected initial event: {other:?}"),
        }
        if got_welcome
            && got_system
            && got_cast
            && got_quick_resume
            && got_onboarding
            && epg_count == 12
        {
            break;
        }
    }
    assert!(got_welcome && got_system && got_cast && got_quick_resume && got_onboarding);
    assert_eq!(epg_count, 12);

    // 2. PLAY_CHANNEL ch_stb (txId = 10)
    ws.send(Message::Text(
        r#"{"type":"PLAY_CHANNEL","txId":10,"channelId":"ch_stb"}"#.into(),
    ))
    .await
    .unwrap();
    let play_ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.last_ack_tx_id == 10
            )
        )
    })
    .await;
    if let TvOsHostEvent::Core(core) = play_ev
        && let CoreEvent::PlayerState { player } = *core
    {
        assert_eq!(player.mode, PlaybackMode::Live);
        assert_eq!(player.channel_id.as_deref(), Some("ch_stb"));
        assert_eq!(player.drm_protected, Some(true));
    }

    // 3. SEEK_TO 10 minutes into archive (txId = 11)
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let target_ms = now_ms - 600_000;
    ws.send(Message::Text(
        format!(r#"{{"type":"SEEK_TO","txId":11,"targetMs":{target_ms}}}"#).into(),
    ))
    .await
    .unwrap();
    let seek_ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.last_ack_tx_id == 11
            )
        )
    })
    .await;
    if let TvOsHostEvent::Core(core) = seek_ev
        && let CoreEvent::PlayerState { player } = *core
    {
        assert_eq!(player.mode, PlaybackMode::Archive);
    }

    // 4. SET_SPEED { speed: 2 } -> abrCap == "720p" (txId = 12)
    ws.send(Message::Text(
        r#"{"type":"SET_SPEED","txId":12,"speed":2}"#.into(),
    ))
    .await
    .unwrap();
    let speed_ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.last_ack_tx_id == 12
            )
        )
    })
    .await;
    if let TvOsHostEvent::Core(core) = speed_ev
        && let CoreEvent::PlayerState { player } = *core
    {
        assert_eq!(player.speed, 2.0);
        assert_eq!(player.abr_cap, Some(AbrCap::P720));
    }

    // 5. LOAD_CATALOG (sweettv movies + youtube recommendations)
    ws.send(Message::Text(
        r#"{"type":"LOAD_CATALOG","source":"sweettv","section":"movies"}"#.into(),
    ))
    .await
    .unwrap();
    let sweet_cat = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::CatalogSlice { source: SourceApp::Sweettv, section, .. } if section == "movies"
            )
        )
    })
    .await;
    if let TvOsHostEvent::Core(core) = sweet_cat
        && let CoreEvent::CatalogSlice { items, .. } = *core
    {
        assert!(!items.is_empty(), "expected sweettv movies items");
    }

    ws.send(Message::Text(
        r#"{"type":"LOAD_CATALOG","source":"youtube","section":"recommendations"}"#.into(),
    ))
    .await
    .unwrap();
    let yt_cat = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::CatalogSlice { source: SourceApp::Youtube, section, .. } if section == "recommendations"
            )
        )
    })
    .await;
    if let TvOsHostEvent::Core(core) = yt_cat
        && let CoreEvent::CatalogSlice { items, .. } = *core
    {
        assert!(!items.is_empty(), "expected youtube recommendations items");
    }

    // 6. ONBOARDING_ACTION (no secret leak)
    ws.send(Message::Text(
        r#"{"type":"ONBOARDING_ACTION","txId":13,"service":"youtube","flow":"signin","action":"start"}"#.into(),
    ))
    .await
    .unwrap();
    let ob_ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(core.as_ref(), CoreEvent::OnboardingState { .. })
        )
    })
    .await;
    let ob_json = serde_json::to_string(&ob_ev).unwrap();
    assert!(!contains_secret_pattern(&ob_json));

    ws.send(Message::Text(
        r#"{"type":"ONBOARDING_ACTION","txId":14,"service":"youtube","flow":"keys","action":"keys_validated","checks":{"key":true,"clientId":true,"secret":true}}"#.into(),
    ))
    .await
    .unwrap();
    let ob_keys_ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::OnboardingState { docs } if docs.iter().any(|d| d.flow == tvos_protocol::OnboardingFlow::Keys)
            )
        )
    })
    .await;
    let ob_keys_json = serde_json::to_string(&ob_keys_ev).unwrap();
    assert!(!contains_secret_pattern(&ob_keys_json));

    // 7. KEY_INPUT must route to SceneActor only (never echoed back to /ws clients)
    ws.send(Message::Text(
        r#"{"type":"KEY_INPUT","key":"INFO","repeat":false}"#.into(),
    ))
    .await
    .unwrap();
    let echo_poll = tokio::time::timeout(Duration::from_millis(50), ws.next()).await;
    if let Ok(Some(Ok(Message::Text(txt)))) = echo_poll {
        let ev: TvOsHostEvent = serde_json::from_str(&txt).unwrap();
        assert!(
            !matches!(ev, TvOsHostEvent::KeyInput { .. }),
            "KEY_INPUT must not be echoed onto /ws: {txt}"
        );
    }

    // 8. SET_PREVIEW_STREAM -> valid 0x02 640x360 JPEG (FF D8 .. FF D9, drmMasked = true)
    ws.send(Message::Text(
        r#"{"type":"SET_PREVIEW_STREAM","enabled":true,"fps":10}"#.into(),
    ))
    .await
    .unwrap();

    let preview_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let msg = tokio::time::timeout_at(preview_deadline, ws.next())
            .await
            .expect("timeout waiting 0x02")
            .unwrap()
            .unwrap();
        if let Message::Binary(bytes) = msg {
            let frame = decode_preview_frame(&bytes).expect("decode 0x02 preview");
            assert!(frame.drm_masked, "drmMasked must be true during DRM playback");
            assert!(frame.jpeg.starts_with(&[0xFF, 0xD8]));
            assert!(frame.jpeg.ends_with(&[0xFF, 0xD9]));
            assert_eq!(parse_jpeg_dimensions(&frame.jpeg), Some((640, 360)));
            break;
        }
    }
    ws.send(Message::Text(
        r#"{"type":"SET_PREVIEW_STREAM","enabled":false}"#.into(),
    ))
    .await
    .unwrap();
    while let Ok(Some(Ok(Message::Binary(_)))) =
        tokio::time::timeout(Duration::from_millis(40), ws.next()).await
    {}

    // 9. 0x01 TOUCH_DELTA (tap + scroll dy=24) -> routes to SceneActor only (zero /ws echo)
    let tap = encode_touch_delta(&TouchDeltaFrame {
        tap: true,
        phase_end: true,
        right_click: false,
        scroll: false,
        dx: 0,
        dy: 0,
    });
    ws.send(Message::Binary(tap.to_vec().into())).await.unwrap();

    let scroll = encode_touch_delta(&TouchDeltaFrame {
        tap: false,
        phase_end: true,
        right_click: false,
        scroll: true,
        dx: 0,
        dy: 24,
    });
    ws.send(Message::Binary(scroll.to_vec().into()))
        .await
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_millis(150);
    while let Ok(Some(msg)) = tokio::time::timeout_at(deadline, ws.next()).await {
        if matches!(&msg, Ok(Message::Binary(b)) if b.first() == Some(&0x02)) {
            continue;
        }
        panic!("0x01 TOUCH_DELTA must not echo KEY_INPUT onto /ws: {msg:?}");
    }

    // 10. INJECT_MOCK_FAULT -> COMMAND_ERROR without advancing lastAckTxId (currently 14)
    ws.send(Message::Text(
        r#"{"type":"INJECT_MOCK_FAULT","fault":"next_command_error","code":"STREAM_UNAVAILABLE"}"#.into(),
    ))
    .await
    .unwrap();
    ws.send(Message::Text(
        r#"{"type":"SET_PAUSED","txId":15,"paused":true}"#.into(),
    ))
    .await
    .unwrap();

    let err_ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::CommandError { tx_id: 15, code: CommandErrorCode::StreamUnavailable, .. }
            )
        )
    })
    .await;
    assert!(matches!(err_ev, TvOsHostEvent::Core(_)));

    // Also invalid SetSpeed { txId: 16, speed: 3 } -> COMMAND_ERROR without advancing lastAckTxId
    ws.send(Message::Text(
        r#"{"type":"SET_SPEED","txId":16,"speed":3}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::CommandError { tx_id: 16, code: CommandErrorCode::InvalidCommand, .. }
            )
        )
    })
    .await;

    // Verify lastAckTxId stayed at 14 (not 15 or 16)
    ws.send(Message::Text(
        r#"{"type":"SET_VOLUME","txId":14,"volume":70}"#.into(),
    ))
    .await
    .unwrap();
    let vol_ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.volume == Some(70)
            )
        )
    })
    .await;
    if let TvOsHostEvent::Core(core) = vol_ev
        && let CoreEvent::PlayerState { player } = *core
    {
        assert_eq!(player.last_ack_tx_id, 14);
    }

    // 11. HTTP Endpoints: /cache/logo/ch_stb, /cache/poster/missing, /, /sw.js, /health
    let (status, headers, body) = http_get(addr, "/cache/logo/ch_stb").await;
    assert_eq!(status, 200);
    assert_eq!(header_val(&headers, "content-type"), Some("image/webp"));
    assert_eq!(header_val(&headers, "access-control-allow-origin"), Some("*"));
    assert_eq!(&body[..4], b"RIFF");

    let (svg_status, svg_headers, svg_body) = http_get(addr, "/cache/poster/missing_demo").await;
    assert_eq!(svg_status, 200);
    assert_eq!(
        header_val(&svg_headers, "content-type"),
        Some("image/svg+xml; charset=utf-8")
    );
    assert_eq!(
        header_val(&svg_headers, "access-control-allow-origin"),
        Some("*")
    );
    assert!(String::from_utf8_lossy(&svg_body).contains("<svg"));

    let (root_status, root_headers, root_body) = http_get(addr, "/").await;
    assert_eq!(root_status, 200);
    assert_eq!(
        header_val(&root_headers, "access-control-allow-origin"),
        Some("*")
    );
    assert!(String::from_utf8_lossy(&root_body).contains("html"));

    let (sw_status, sw_headers, _) = http_get(addr, "/sw.js").await;
    assert_eq!(sw_status, 200);
    assert_eq!(header_val(&sw_headers, "cache-control"), Some("no-cache"));

    let (health_status, health_headers, health_body) = http_get(addr, "/health").await;
    assert_eq!(health_status, 200);
    assert_eq!(
        header_val(&health_headers, "access-control-allow-origin"),
        Some("*")
    );
    let h: serde_json::Value = serde_json::from_slice(&health_body).unwrap();
    assert_eq!(h["status"], "ok");
    assert_eq!(h["protocolVersion"], 1);
    assert_eq!(h["castOwner"], "shell");
    assert!(h["rssBytes"].is_u64());

    let _ = ws.close(None).await;
    srv.shutdown().await;
    runtime.shutdown().await;
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[tokio::test]
async fn cast_takeover_pauses_player_saves_quick_resume_and_returns_in_zero_ms() {
    let runtime = CoreRuntime::new(CoreConfig {
        headless: true,
        data_dir: None,
        ram_cap_mb: 45,
        tv_shell_path: optional_tv_shell_path(),
        ..Default::default()
    })
    .await
    .expect("boot CoreRuntime");

    let srv = start_server(
        Arc::clone(&runtime) as Arc<dyn tvos_server::CoreBackend>,
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            remote_dist: None,
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
    )
    .await
    .expect("start server");

    let ws_url = format!("ws://{}/ws", srv.local_addr());
    let (mut ws, _) = connect_async(&ws_url).await.expect("connect WS");

    // Start playing ch_stb
    ws.send(Message::Text(
        r#"{"type":"PLAY_CHANNEL","txId":1,"channelId":"ch_stb"}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.last_ack_tx_id == 1 && !player.paused
            )
        )
    })
    .await;

    // Trigger AirPlay mirroring takeover
    let cast_snap = runtime
        .trigger_cast_takeover(CastReceiverKind::Airplay, Some("iPhone 15 Pro"))
        .expect("airplay takeover");
    assert_eq!(cast_snap.owner, CastOwner::Airplay);

    // Player paused and QuickResumeCapsule persisted
    assert!(runtime.player_controller().snapshot().paused);
    let capsules = runtime.quick_resume_store().list("default").expect("qr list");
    assert_eq!(capsules.len(), 1);
    assert_eq!(
        capsules[0].capsule.media_ref.as_ref().map(|m| m.id.as_str()),
        Some("ch_stb")
    );

    // SceneEngine overlay remains active (preview capture succeeds during cast!)
    let frame = runtime
        .scene_actor()
        .capture_preview(true, 1_000, 1_000)
        .await
        .expect("scene preview stays active during cast");
    assert_eq!(parse_jpeg_dimensions(&frame.jpeg), Some((640, 360)));

    // Release back to shell
    let shell_snap = runtime.release_cast_to_shell();
    assert_eq!(shell_snap.owner, CastOwner::Shell);

    // Also test MOCK_SIMULATE_CAST via WS
    ws.send(Message::Text(
        r#"{"type":"MOCK_SIMULATE_CAST","owner":"miracast"}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::CastState { cast } if cast.owner == CastOwner::Miracast
            )
        )
    })
    .await;

    ws.send(Message::Text(
        r#"{"type":"CAST_CONTROL","txId":2,"action":"return_shell"}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::CastState { cast } if cast.owner == CastOwner::Shell
            )
        )
    })
    .await;

    let _ = ws.close(None).await;
    srv.shutdown().await;
    runtime.shutdown().await;
}

#[tokio::test]
async fn tv_shell_send_command_routes_into_core_dispatcher() {
    let Some(shell_bundle) = optional_tv_shell_path() else {
        eprintln!(
            "SKIP tv_shell_send_command_routes_into_core_dispatcher: optional built artifact missing at {} (build @tvos/tv-shell or set ZEPHYR_CLIENT_DIR)",
            client_dir().join("apps/tv-shell/dist/tv-shell.js").display()
        );
        return;
    };
    let runtime = CoreRuntime::new(CoreConfig {
        headless: true,
        data_dir: None,
        ram_cap_mb: 45,
        tv_shell_path: Some(shell_bundle),
        ..Default::default()
    })
    .await
    .expect("boot CoreRuntime");

    let srv = start_server(
        Arc::clone(&runtime) as Arc<dyn tvos_server::CoreBackend>,
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            remote_dist: None,
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
    )
    .await
    .expect("start server");

    let ws_url = format!("ws://{}/ws", srv.local_addr());
    let (mut ws, _) = connect_async(&ws_url).await.expect("connect WS");

    // First OK enters SWEET.TV app on Home screen (routed to SceneActor without /ws echo)
    ws.send(Message::Text(
        r#"{"type":"KEY_INPUT","key":"OK","repeat":false}"#.into(),
    ))
    .await
    .unwrap();

    // Allow React effect/timer in QuickJS to settle
    tokio::time::sleep(Duration::from_millis(100)).await;

    // Second OK activates focused channel card (ch_stb) -> tv-shell.js calls __TVOS_HOST__.sendCommand(PLAY_CHANNEL)
    ws.send(Message::Text(
        r#"{"type":"KEY_INPUT","key":"OK","repeat":false}"#.into(),
    ))
    .await
    .unwrap();

    let ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.mode == PlaybackMode::Live && player.channel_id.as_deref() == Some("ch_stb")
            )
        )
    })
    .await;
    assert!(matches!(ev, TvOsHostEvent::Core(_)));

    let stats = runtime.scene_actor().query_stats().await.expect("scene stats");
    assert!(stats.0 > 5, "tv-shell must have mounted nodes");

    let _ = ws.close(None).await;
    srv.shutdown().await;
    runtime.shutdown().await;
}

#[tokio::test]
async fn plugins_sandbox_and_handoff_wired_in_core() {
    let runtime = CoreRuntime::new(CoreConfig::default())
        .await
        .expect("boot CoreRuntime");

    let handoff = runtime
        .validate_cast_handoff(&HandoffRequest {
            url: "https://cdn.example.com/live/stream.m3u8".to_owned(),
            ..Default::default()
        })
        .expect("valid cast handoff");
    assert!(!handoff.browser_launched);
    assert_eq!(handoff.stream.url, "https://cdn.example.com/live/stream.m3u8");

    let js_script = r#"
        tvos.register(function(q) {
            return {
                mode: "streams_feed",
                streams: [{
                    url: "https://cdn.example.com/test.m3u8",
                    protocol: "hls",
                    headers: {},
                    title: "Test Stream",
                    subtitles: []
                }],
                total: 1,
                offset: 0
            };
        });
    "#;
    let batch = runtime
        .run_quickjs_plugin(
            js_script,
            &PluginQuery {
                mode: ZeroUiMode::StreamsFeed,
                action: "query".to_owned(),
                section: Some("live".to_owned()),
                query: None,
                content_id: None,
                offset: 0,
                limit: 10,
            },
        )
        .expect("run QuickJS plugin");
    assert_eq!(batch.streams.len(), 1);

    runtime.shutdown().await;
}

#[tokio::test]
async fn command_error_is_isolated_to_originating_ws_client() {
    let runtime = CoreRuntime::new(CoreConfig::default())
        .await
        .expect("boot CoreRuntime");

    let srv = start_server(
        Arc::clone(&runtime) as Arc<dyn tvos_server::CoreBackend>,
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            remote_dist: None,
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
    )
    .await
    .expect("start server");

    let ws_url = format!("ws://{}/ws", srv.local_addr());
    let (mut ws_a, _) = connect_async(&ws_url).await.expect("connect WS A");
    let (mut ws_b, _) = connect_async(&ws_url).await.expect("connect WS B");

    // Drain 17 initial handshake events (5 header + 12 EPG slices) on both clients
    for _ in 0..17 {
        let _ = tokio::time::timeout(Duration::from_secs(2), ws_a.next())
            .await
            .expect("drain A")
            .unwrap()
            .unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(2), ws_b.next())
            .await
            .expect("drain B")
            .unwrap()
            .unwrap();
    }

    // Client A triggers a runtime OUT_OF_WINDOW COMMAND_ERROR (SEEK_TO while Idle)
    ws_a.send(Message::Text(
        r#"{"type":"SEEK_TO","txId":777,"targetMs":1}"#.into(),
    ))
    .await
    .unwrap();

    let err_ev = next_matching_event(&mut ws_a, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::CommandError { tx_id: 777, code: CommandErrorCode::OutOfWindow, .. }
            )
        )
    })
    .await;
    assert!(matches!(err_ev, TvOsHostEvent::Core(_)));

    // Client B must NOT receive Client A's COMMAND_ERROR
    let b_leak = tokio::time::timeout(Duration::from_millis(200), ws_b.next()).await;
    assert!(
        b_leak.is_err(),
        "Client B unexpectedly received event from Client A's COMMAND_ERROR: {b_leak:?}"
    );

    // Subsequent broadcast event from Client A's PLAY_CHANNEL still reaches Client B cleanly
    ws_a.send(Message::Text(
        r#"{"type":"PLAY_CHANNEL","txId":1,"channelId":"ch_stb"}"#.into(),
    ))
    .await
    .unwrap();
    let b_first = tokio::time::timeout(Duration::from_secs(2), ws_b.next())
        .await
        .expect("Client B receives broadcast PLAYER_STATE")
        .unwrap()
        .unwrap();
    let b_core: CoreEvent = serde_json::from_str(&b_first.into_text().unwrap()).unwrap();
    assert!(
        matches!(b_core, CoreEvent::PlayerState { ref player } if player.last_ack_tx_id == 1),
        "expected Client B first event after error to be PLAYER_STATE, got {b_core:?}"
    );

    let _ = ws_a.close(None).await;
    let _ = ws_b.close(None).await;
    srv.shutdown().await;
    runtime.shutdown().await;
}

#[tokio::test]
async fn key_input_routes_to_scene_only_and_is_not_echoed_to_ws_clients() {
    let shell_bundle = optional_tv_shell_path();
    let has_tv_shell = shell_bundle.is_some();
    let runtime = CoreRuntime::new(CoreConfig {
        headless: true,
        data_dir: None,
        ram_cap_mb: 45,
        tv_shell_path: shell_bundle,
        ..Default::default()
    })
    .await
    .expect("boot CoreRuntime");

    let srv = start_server(
        Arc::clone(&runtime) as Arc<dyn tvos_server::CoreBackend>,
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            remote_dist: None,
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
    )
    .await
    .expect("start server");

    let ws_url = format!("ws://{}/ws", srv.local_addr());
    let (mut ws_a, _) = connect_async(&ws_url).await.expect("connect WS A");
    let (mut ws_b, _) = connect_async(&ws_url).await.expect("connect WS B");

    for _ in 0..17 {
        let _ = tokio::time::timeout(Duration::from_secs(2), ws_a.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(2), ws_b.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }

    // Send KEY_INPUT INFO from Client A -> neither Client A nor Client B may see a KEY_INPUT echo
    ws_a.send(Message::Text(
        r#"{"type":"KEY_INPUT","key":"INFO","repeat":false}"#.into(),
    ))
    .await
    .unwrap();

    assert!(
        tokio::time::timeout(Duration::from_millis(50), ws_a.next())
            .await
            .is_err(),
        "Client A must not receive KEY_INPUT echo"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), ws_b.next())
            .await
            .is_err(),
        "Client B must not receive KEY_INPUT echo"
    );

    // Send 0x01 TOUCH_DELTA (tap: true, phase_end: true) from Client A -> routes OK to SceneActor/tv-shell.js
    // with zero KEY_INPUT echoes on Client A or Client B, opening SWEET.TV from Home
    let tap = encode_touch_delta(&TouchDeltaFrame {
        tap: true,
        phase_end: true,
        right_click: false,
        scroll: false,
        dx: 0,
        dy: 0,
    });
    ws_a.send(Message::Binary(tap.to_vec().into()))
        .await
        .unwrap();

    assert!(
        tokio::time::timeout(Duration::from_millis(50), ws_a.next())
            .await
            .is_err(),
        "Client A must not receive KEY_INPUT echo from 0x01 TOUCH_DELTA"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), ws_b.next())
            .await
            .is_err(),
        "Client B must not receive KEY_INPUT echo from 0x01 TOUCH_DELTA"
    );

    if has_tv_shell {
        // Send second 0x01 TOUCH_DELTA tap to activate focused ch_stb card -> proves SceneActor/tv-shell.js
        // received both TOUCH_DELTA taps and emitted PLAY_CHANNEL -> PLAYER_STATE
        ws_a.send(Message::Binary(tap.to_vec().into()))
            .await
            .unwrap();

        let ev = next_matching_event(&mut ws_b, |ev| {
            matches!(
                ev,
                TvOsHostEvent::Core(core) if matches!(
                    core.as_ref(),
                    CoreEvent::PlayerState { player } if player.mode == PlaybackMode::Live && player.channel_id.as_deref() == Some("ch_stb")
                )
            )
        })
        .await;
        assert!(matches!(ev, TvOsHostEvent::Core(_)));
    } else {
        eprintln!(
            "NOTE key_input_routes_to_scene_only_and_is_not_echoed_to_ws_clients: skipped tv-shell PLAY_CHANNEL roundtrip because optional built artifact {} is absent",
            client_dir().join("apps/tv-shell/dist/tv-shell.js").display()
        );
    }

    let _ = ws_a.close(None).await;
    let _ = ws_b.close(None).await;
    srv.shutdown().await;
    runtime.shutdown().await;
}

#[tokio::test]
async fn cast_takeover_rolls_back_receiver_when_arbitrator_fails() {
    let runtime = CoreRuntime::new(CoreConfig::default())
        .await
        .expect("boot CoreRuntime");

    // Pre-acquire arbitrator lease with a foreign cast holder so acquire_cast for AirPlay fails with Busy
    runtime
        .arbitrator()
        .acquire_cast(CastOwner::Miracast, "foreign-miracast", Some("Other PC"), None)
        .expect("acquire foreign cast");

    let err = runtime
        .trigger_cast_takeover(CastReceiverKind::Airplay, Some("iPhone 15"))
        .expect_err("takeover must fail when arbitrator is busy");
    assert!(err.contains("busy") || err.contains("held"));

    // cast_manager must have rolled back so no receiver remains active
    assert_eq!(runtime.cast_manager().active_receiver(), None);
    assert_eq!(runtime.arbitrator().current_state().owner, CastOwner::Miracast);

    runtime.shutdown().await;
}

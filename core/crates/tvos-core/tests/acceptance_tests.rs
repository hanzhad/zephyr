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
use tvos_player::{PipGeometry, PlaneMode};
use tvos_plugins::{PluginQuery, ZeroUiMode};
use tvos_protocol::{
    AbrCap, AudioOutput, CastOwner, CecPowerState, CommandErrorCode, CoreEvent, DisplayArbitrator,
    LocaleCode, PlaybackMode, PlayerController, TouchDeltaFrame, TvOsHostEvent, WebAppName,
    contains_secret_pattern, decode_preview_frame, encode_touch_delta,
};
use tvos_server::{ServerConfig, start_server};
use tvos_store::{DEFAULT_RAM_BUDGET_BYTES, RamStore, RamStoreConfig};

const STREAMS_FEED_WAT: &[u8] = include_bytes!("../../tvos-plugins/fixtures/streams_feed.wat");

fn client_dir() -> PathBuf {
    std::env::var_os("ZEPHYR_CLIENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../client"))
}

fn optional_tv_shell_path() -> Option<PathBuf> {
    let p = client_dir().join("apps/tv-shell/dist/tv-shell.js");
    p.exists().then_some(p)
}

fn simulator_dist_dir(fallback_root: &std::path::Path) -> PathBuf {
    let repo_dist = client_dir().join("apps/simulator/dist");
    if repo_dist.exists() {
        return repo_dist;
    }
    let fixture = fallback_root.join("simulator-dist-fixture");
    let assets = fixture.join("assets");
    std::fs::create_dir_all(&assets).expect("create simulator fixture assets dir");
    std::fs::write(
        fixture.join("index.html"),
        b"<!doctype html><html><body>Simulator Fixture</body></html>",
    )
    .expect("write simulator fixture index.html");
    std::fs::write(assets.join("app.js"), b"console.info('sim');")
        .expect("write simulator fixture app.js");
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
async fn ws_client_full_playback_speed_abr_epg_prefs_cast_cec_and_persistence_roundtrip() {
    let data_dir = std::env::temp_dir().join(format!("tvos-accept-persist-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    let sim_dist = simulator_dist_dir(&data_dir);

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
            remote_dist: Some(sim_dist.clone()),
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
    )
    .await
    .expect("start server");

    let addr = srv.local_addr();

    // Verify simulator dist static serving + Cache-Control: no-cache on JS/HTML
    let (sim_status, sim_headers, sim_body) = http_get(addr, "/").await;
    assert_eq!(sim_status, 200);
    assert_eq!(header_val(&sim_headers, "cache-control"), Some("no-cache"));
    let sim_html = String::from_utf8_lossy(&sim_body);
    assert!(sim_html.contains("<!doctype") || sim_html.contains("<html"));

    let assets_dir = sim_dist.join("assets");
    if let Ok(entries) = std::fs::read_dir(&assets_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".js") {
                let (js_status, js_headers, _) = http_get(addr, &format!("/assets/{name}")).await;
                assert_eq!(js_status, 200);
                assert_eq!(header_val(&js_headers, "cache-control"), Some("no-cache"));
                break;
            }
        }
    }

    let ws_url = format!("ws://{addr}/ws");
    let (mut ws, _) = connect_async(&ws_url).await.expect("connect WS");

    // 1. PLAY_CONTENT VOD (vod_dune2) + SET_PAUSED
    ws.send(Message::Text(
        r#"{"type":"PLAY_CONTENT","txId":1,"source":"vod","contentId":"vod_dune2","startOffsetMs":15000}"#.into(),
    ))
    .await
    .unwrap();
    let vod_ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.last_ack_tx_id == 1 && player.mode == PlaybackMode::Vod
            )
        )
    })
    .await;
    if let TvOsHostEvent::Core(core) = vod_ev
        && let CoreEvent::PlayerState { player } = *core
    {
        assert_eq!(player.content_id.as_deref(), Some("vod_dune2"));
        assert_eq!(player.position_ms, 15_000);
    }

    ws.send(Message::Text(
        r#"{"type":"SET_PAUSED","txId":2,"paused":true}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.last_ack_tx_id == 2 && player.paused
            )
        )
    })
    .await;

    // 2. PLAY_CHANNEL + table-driven SET_SPEED 720p ABR cap boundary (> 1.25)
    ws.send(Message::Text(
        r#"{"type":"PLAY_CHANNEL","txId":3,"channelId":"ch_stb"}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.last_ack_tx_id == 3 && player.mode == PlaybackMode::Live
            )
        )
    })
    .await;

    for (tx, (speed_json, expected_speed, expected_cap)) in (4u64..).zip([
        ("1.5", 1.5, AbrCap::P720),
        ("2", 2.0, AbrCap::P720),
        ("1.25", 1.25, AbrCap::P1080),
        ("1", 1.0, AbrCap::P1080),
    ]) {
        ws.send(Message::Text(
            format!(r#"{{"type":"SET_SPEED","txId":{tx},"speed":{speed_json}}}"#).into(),
        ))
        .await
        .unwrap();
        let ev = next_matching_event(&mut ws, |ev| {
            matches!(
                ev,
                TvOsHostEvent::Core(core) if matches!(
                    core.as_ref(),
                    CoreEvent::PlayerState { player } if player.last_ack_tx_id == tx
                )
            )
        })
        .await;
        if let TvOsHostEvent::Core(core) = ev
            && let CoreEvent::PlayerState { player } = *core
        {
            assert!((player.speed - expected_speed).abs() < 1e-6);
            assert_eq!(player.abr_cap, Some(expected_cap));
        }
    }

    // 3. Out-of-window SEEK_TO -> COMMAND_ERROR without advancing lastAckTxId (currently 7)
    ws.send(Message::Text(
        r#"{"type":"SEEK_TO","txId":99,"targetMs":1}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::CommandError { tx_id: 99, code: CommandErrorCode::OutOfWindow, .. }
            )
        )
    })
    .await;

    // 4. STEP_PROGRAM Prev -> Archive, then STOP_PLAYBACK -> Idle (drmMasked = false on 0x02)
    ws.send(Message::Text(
        r#"{"type":"STEP_PROGRAM","txId":8,"direction":"prev"}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.last_ack_tx_id == 8 && player.mode == PlaybackMode::Archive
            )
        )
    })
    .await;

    ws.send(Message::Text(
        r#"{"type":"STOP_PLAYBACK","txId":9}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::PlayerState { player } if player.last_ack_tx_id == 9 && player.mode == PlaybackMode::Idle
            )
        )
    })
    .await;

    ws.send(Message::Text(
        r#"{"type":"SET_PREVIEW_STREAM","enabled":true,"fps":15}"#.into(),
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
            let frame = decode_preview_frame(&bytes).expect("decode 0x02");
            assert!(!frame.drm_masked, "drmMasked must be false when Idle");
            assert_eq!(parse_jpeg_dimensions(&frame.jpeg), Some((640, 360)));
            break;
        }
    }
    ws.send(Message::Text(
        r#"{"type":"SET_PREVIEW_STREAM","enabled":false}"#.into(),
    ))
    .await
    .unwrap();

    // 5. SUBSCRIBE_EPG
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    ws.send(Message::Text(
        format!(
            r#"{{"type":"SUBSCRIBE_EPG","channelIds":["ch_1plus1"],"fromMs":{},"toMs":{}}}"#,
            now_ms - 3_600_000,
            now_ms + 3_600_000
        )
        .into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::EpgSlice { channel_id, programs, .. } if channel_id == "ch_1plus1" && !programs.is_empty()
            )
        )
    })
    .await;

    // 6. TOGGLE_FAVOURITE + SET_SYSTEM_PREF + secret rejection
    ws.send(Message::Text(
        r#"{"type":"TOGGLE_FAVOURITE","txId":10,"favKey":"vod:vod_dune2"}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::SystemState { system } if system.favourites.iter().any(|f| f == "vod:vod_dune2")
            )
        )
    })
    .await;

    ws.send(Message::Text(
        r#"{"type":"SET_SYSTEM_PREF","txId":11,"lang":"uk","audioOut":"headphones","qualityCap":"720p"}"#.into(),
    ))
    .await
    .unwrap();
    let sys_ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::SystemState { system }
                    if system.lang == LocaleCode::Uk
                    && system.audio_out == AudioOutput::Headphones
                    && system.quality_cap == AbrCap::P720
            )
        )
    })
    .await;
    assert!(matches!(sys_ev, TvOsHostEvent::Core(_)));

    // Secret-bearing commands must return COMMAND_ERROR without advancing lastAckTxId
    ws.send(Message::Text(
        r#"{"type":"TOGGLE_FAVOURITE","txId":50,"favKey":"AIzaSyDummyGoogleApiKey1234567890"}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::CommandError { tx_id: 50, code: CommandErrorCode::InvalidCommand, .. }
            )
        )
    })
    .await;

    // 7. CAST_CONTROL (webapp) + CEC_CONTROL (standby / wake)
    ws.send(Message::Text(
        r#"{"type":"CAST_CONTROL","txId":12,"action":"launch_webapp","appName":"netflix"}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::CastState { cast }
                    if cast.owner == CastOwner::Webapp && cast.app_name == Some(WebAppName::Netflix)
            )
        )
    })
    .await;

    ws.send(Message::Text(
        r#"{"type":"CAST_CONTROL","txId":13,"action":"return_shell"}"#.into(),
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

    ws.send(Message::Text(
        r#"{"type":"CEC_CONTROL","txId":14,"action":"standby"}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::SystemState { system } if system.cec_state == CecPowerState::Standby
            )
        )
    })
    .await;

    ws.send(Message::Text(
        r#"{"type":"CEC_CONTROL","txId":15,"action":"wake"}"#.into(),
    ))
    .await
    .unwrap();
    next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::SystemState { system } if system.cec_state == CecPowerState::On
            )
        )
    })
    .await;

    // 8. 0x01 binary TOUCH_DELTA table (right_click & scroll -> SceneActor only, zero /ws KEY_INPUT echo)
    while let Ok(Some(Ok(_))) = tokio::time::timeout(Duration::from_millis(40), ws.next()).await {}
    for frame in [
        TouchDeltaFrame {
            tap: false,
            phase_end: true,
            right_click: true,
            scroll: false,
            dx: 0,
            dy: 0,
        },
        TouchDeltaFrame {
            tap: false,
            phase_end: true,
            right_click: false,
            scroll: true,
            dx: 0,
            dy: -24,
        },
        TouchDeltaFrame {
            tap: false,
            phase_end: true,
            right_click: false,
            scroll: true,
            dx: 24,
            dy: 0,
        },
        TouchDeltaFrame {
            tap: false,
            phase_end: true,
            right_click: false,
            scroll: true,
            dx: -24,
            dy: 0,
        },
    ] {
        let bytes = encode_touch_delta(&frame);
        ws.send(Message::Binary(bytes.to_vec().into())).await.unwrap();
    }
    let touch_echo = tokio::time::timeout(Duration::from_millis(50), ws.next()).await;
    assert!(
        touch_echo.is_err(),
        "0x01 TOUCH_DELTA must not echo KEY_INPUT onto /ws: {touch_echo:?}"
    );

    // 9. SAVE_QUICK_RESUME -> QUICK_RESUME_LIST + restart persistence check
    ws.send(Message::Text(
        serde_json::json!({
            "type": "SAVE_QUICK_RESUME",
            "capsule": {
                "appId": "youtube",
                "section": "subscriptions",
                "filter": "all",
                "focusKey": "yt_carpathians_4k",
                "scrollIndex": 2,
                "navStack": [{"key": "subscriptions", "title": "Subscriptions"}],
                "mediaRef": {"kind": "youtube", "id": "yt_carpathians_4k", "positionMs": 42000},
                "updatedAtMs": now_ms
            }
        })
        .to_string()
        .into(),
    ))
    .await
    .unwrap();
    let qr_ev = next_matching_event(&mut ws, |ev| {
        matches!(
            ev,
            TvOsHostEvent::Core(core) if matches!(
                core.as_ref(),
                CoreEvent::QuickResumeList { capsules }
                    if capsules.iter().any(|c| c.focus_key == "yt_carpathians_4k")
            )
        )
    })
    .await;
    assert!(!contains_secret_pattern(&serde_json::to_string(&qr_ev).unwrap()));

    let _ = ws.close(None).await;
    srv.shutdown().await;
    runtime.shutdown().await;

    // Reopen CoreRuntime with the same data_dir and verify QuickResume + prefs survived
    let reopened = CoreRuntime::new(CoreConfig {
        headless: true,
        data_dir: Some(data_dir.clone()),
        ram_cap_mb: 45,
        tv_shell_path: None,
        ..Default::default()
    })
    .await
    .expect("reopen CoreRuntime");
    let persisted_capsules = reopened
        .quick_resume_store()
        .list("default")
        .expect("list persisted capsules");
    assert!(
        persisted_capsules
            .iter()
            .any(|e| e.capsule.focus_key == "yt_carpathians_4k")
    );
    assert_eq!(
        reopened.state_store().get_pref("lang").unwrap().as_deref(),
        Some("Uk")
    );
    assert!(
        reopened
            .state_store()
            .get_resume("sw:movie:missing")
            .unwrap()
            .is_none()
    );
    reopened.shutdown().await;
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[tokio::test]
async fn core_runtime_ram_store_zstd_pip_wasm_plugin_and_cast_arbiter_acceptance() {
    let runtime = CoreRuntime::new(CoreConfig {
        headless: true,
        data_dir: None,
        ram_cap_mb: 45,
        tv_shell_path: optional_tv_shell_path(),
        ..Default::default()
    })
    .await
    .expect("boot CoreRuntime");

    // 1. RamStore 45 MB cap + catalog.zst zstd snapshot round-trip
    let ram = runtime.ram_store();
    assert!(ram.ram_bytes_used() <= DEFAULT_RAM_BUDGET_BYTES);
    let snap_path = ram.catalog_snapshot_path();
    let zst_len = ram
        .save_catalog_snapshot(Some(&snap_path), 1_700_000_000_000)
        .expect("save catalog.zst");
    assert!(zst_len > 0);

    let cold_dir = std::env::temp_dir().join(format!("tvos-accept-cold-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cold_dir);
    let cold_ram = RamStore::new(
        RamStoreConfig::new(&cold_dir, DEFAULT_RAM_BUDGET_BYTES).expect("45 MB budget"),
    )
    .expect("cold RamStore");
    let loaded = cold_ram
        .load_catalog_snapshot(Some(&snap_path))
        .expect("load catalog.zst");
    assert_eq!(loaded.channels.len(), 12);
    assert_eq!(cold_ram.channels().len(), 12);
    let _ = std::fs::remove_dir_all(&cold_dir);

    // 2. PiP plane transitions & single_decoder_poster_only via CoreRuntime player_controller
    let player = runtime.player_controller();
    player
        .execute_command(
            &tvos_protocol::ClientCommand::PlayChannel {
                tx_id: 1,
                channel_id: "ch_stb".to_owned(),
                start_timestamp_ms: None,
            },
            1_700_000_001_000,
        )
        .expect("play channel");
    assert_eq!(player.plane_state(), PlaneMode::Fullscreen);
    assert!(player.single_decoder_poster_only());

    let pip = player.set_pip_mode(true, None).expect("enable PiP");
    assert_eq!(pip, PlaneMode::Pip(PipGeometry::DEFAULT_1080P));
    assert!(player.single_decoder_poster_only());

    let back_fs = player.set_pip_mode(false, None).expect("exit PiP");
    assert_eq!(back_fs, PlaneMode::Fullscreen);
    assert!(player.single_decoder_poster_only());

    // 3. AirPlay audio-only callback pauses active player without taking display ownership
    if let Some(pin) = runtime.cast_manager().airplay_pin() {
        let pair = format!("POST /pair-setup RTSP/1.0\r\nCSeq: 1\r\nContent-Length: 4\r\n\r\n{pin}");
        runtime
            .cast_manager()
            .feed_airplay_rtsp(pair.as_bytes())
            .unwrap();
    }
    runtime
        .cast_manager()
        .feed_airplay_rtsp(
            b"SETUP rtsp://127.0.0.1/1 RTSP/1.0\r\nCSeq: 2\r\nTransport: RTP/AVP/UDP;unicast;mode=record\r\n\r\n",
        )
        .unwrap();
    assert!(player.snapshot().paused);
    assert_eq!(runtime.arbitrator().current_state().owner, CastOwner::Shell);

    // 4. MiracastService M1-M7 connect -> CastOwner::Miracast -> teardown -> Shell
    let ms = runtime.miracast_service();
    ms.feed_rtsp(b"OPTIONS * RTSP/1.0\r\nCSeq: 1\r\nRequire: org.wfa.wfd1.0\r\n\r\n")
        .unwrap();
    let m4_m5 = concat!(
        "wfd_presentation_URL: rtsp://192.168.1.50/wfd1.0/streamid=0 none\r\n",
        "wfd_video_formats: 00 00 01 10 00000100 00000000 00000000 00 0000 0000 00 none none\r\n",
        "wfd_trigger_method: SETUP\r\n"
    );
    let m4_req = format!(
        "SET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 2\r\nContent-Length: {}\r\n\r\n{}",
        m4_m5.len(),
        m4_m5
    );
    ms.feed_rtsp(m4_req.as_bytes()).unwrap();
    ms.feed_rtsp(b"RTSP/1.0 200 OK\r\nCSeq: 2\r\nSession: 7F3A9C21;timeout=30\r\n\r\n")
        .unwrap();
    let m7 = ms
        .feed_rtsp(b"RTSP/1.0 200 OK\r\nCSeq: 3\r\n\r\n")
        .unwrap();
    assert!(m7.is_playing);
    assert_eq!(ms.current_cast_state().owner, CastOwner::Miracast);
    ms.teardown().unwrap();
    assert_eq!(ms.current_cast_state().owner, CastOwner::Shell);

    // 5. WASM plugin sandbox wired in CoreRuntime
    let (batch, fuel) = runtime
        .run_wasm_plugin(STREAMS_FEED_WAT, &PluginQuery::probe(ZeroUiMode::StreamsFeed))
        .expect("run WASM streams_feed plugin");
    assert_eq!(batch.streams.len(), 1);
    assert!(fuel > 0);

    runtime.shutdown().await;
}

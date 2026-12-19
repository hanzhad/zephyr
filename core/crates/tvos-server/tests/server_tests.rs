use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tvos_protocol::{
    AbrCap, AudioOutput, CastOwner, CastStateSnapshot, CecPowerState, ChannelSummary, ClientCommand,
    CommandErrorCode, CoreEvent, EpgProgram, LocaleCode, NavigationKey, NetworkKind,
    PlaybackMode, PlayerSnapshot, PreviewFrame, SystemStateSnapshot, TouchDeltaFrame,
    decode_preview_frame, encode_touch_delta,
};
use tvos_server::{BoxFuture, CoreBackend, HealthSnapshot, ServerConfig, start_server};
use tvos_store::{RamStore, RamStoreConfig};

struct MockBackend {
    events_tx: broadcast::Sender<CoreEvent>,
    ram: RamStore,
    player: Mutex<PlayerSnapshot>,
    touch_keys: Mutex<Vec<NavigationKey>>,
}

impl MockBackend {
    fn new(tmp_dir: PathBuf) -> Self {
        let (events_tx, _) = broadcast::channel(128);
        let cfg = RamStoreConfig::for_testing(tmp_dir, 4 * 1024 * 1024, 2 * 1024 * 1024)
            .expect("valid RamStoreConfig");
        let ram = RamStore::new(cfg).expect("init RamStore");
        // Seed a 4x4 RGBA WebP logo for ch_stb
        let rgba = [0x00, 0xD2, 0xC6, 0xFF].repeat(16);
        ram.put_logo_rgba("cache://logo/ch_stb", 4, 4, &rgba)
            .expect("seed ch_stb logo");
        Self {
            events_tx,
            ram,
            player: Mutex::new(PlayerSnapshot::idle(1_000)),
            touch_keys: Mutex::new(Vec::new()),
        }
    }
}

impl CoreBackend for MockBackend {
    fn initial_connect_events(&self) -> Vec<CoreEvent> {
        let player = self.player.lock().expect("player lock").clone();
        vec![
            CoreEvent::welcome(
                player,
                vec![ChannelSummary {
                    id: "ch_stb".to_owned(),
                    number: 1,
                    title: "СТБ HD".to_owned(),
                    logo_uri: "cache://logo/ch_stb".to_owned(),
                    archive_hours: 168,
                    categories: Some(vec!["main".to_owned()]),
                    favourite: Some(true),
                }],
            ),
            CoreEvent::SystemState {
                system: SystemStateSnapshot {
                    lang: LocaleCode::Ru,
                    audio_out: AudioOutput::Hdmi,
                    cec_state: CecPowerState::On,
                    quality_cap: AbrCap::P1080,
                    favourites: vec!["ch:ch_stb".to_owned()],
                    resume_positions: BTreeMap::new(),
                    yt_keys_configured: false,
                    yt_signed_in: false,
                    yt_profiles: None,
                    active_yt_profile_id: None,
                    yt_has_channel: None,
                    sweettv_signed_in: true,
                    device_ip: "127.0.0.1".to_owned(),
                    network_kind: NetworkKind::Ethernet,
                },
            },
            CoreEvent::CastState {
                cast: CastStateSnapshot {
                    owner: CastOwner::Shell,
                    device_name: None,
                    pin_code: None,
                    app_name: None,
                    since_ms: 0,
                },
            },
            CoreEvent::QuickResumeList {
                capsules: Vec::new(),
            },
            CoreEvent::OnboardingState { docs: Vec::new() },
            CoreEvent::EpgSlice {
                channel_id: "ch_stb".to_owned(),
                programs: vec![EpgProgram {
                    id: "epg_1".to_owned(),
                    channel_id: "ch_stb".to_owned(),
                    title: "Тест".to_owned(),
                    subtitle: None,
                    start_ms: 500,
                    end_ms: 2_500,
                    poster_uri: None,
                    can_archive: Some(true),
                }],
                request_id: None,
                stale: None,
                revalidating: None,
                fetched_at_ms: None,
            },
        ]
    }

    fn subscribe_events(&self) -> broadcast::Receiver<CoreEvent> {
        self.events_tx.subscribe()
    }

    fn handle_command(&self, cmd: ClientCommand) -> BoxFuture<'_, Vec<CoreEvent>> {
        Box::pin(async move {
            let mut p = self.player.lock().expect("player lock");
            if let ClientCommand::PlayChannel {
                tx_id, channel_id, ..
            } = cmd
            {
                p.mode = PlaybackMode::Live;
                p.channel_id = Some(channel_id);
                p.drm_protected = Some(true);
                p.ack_tx(tx_id, 2_000);
                let ev = CoreEvent::PlayerState { player: p.clone() };
                let _ = self.events_tx.send(ev);
            }
            Vec::new()
        })
    }

    fn handle_touch_delta(&self, frame: TouchDeltaFrame) -> BoxFuture<'_, Vec<NavigationKey>> {
        Box::pin(async move {
            let mut out = Vec::new();
            if frame.tap {
                out.push(NavigationKey::Ok);
            }
            if frame.right_click {
                out.push(NavigationKey::Back);
            }
            self.touch_keys.lock().expect("touch lock").extend(out.iter().copied());
            out
        })
    }

    fn capture_preview_frame(&self) -> BoxFuture<'_, Option<PreviewFrame>> {
        Box::pin(async move {
            let drm = self
                .player
                .lock()
                .expect("player lock")
                .drm_protected
                .unwrap_or(false);
            Some(PreviewFrame {
                drm_masked: drm,
                timestamp_ms: 1234,
                jpeg: vec![0xFF, 0xD8, 0xFF, 0xD9],
            })
        })
    }

    fn tick_playback(&self) -> BoxFuture<'_, Option<PlayerSnapshot>> {
        Box::pin(async move {
            let p = self.player.lock().expect("player lock").clone();
            if p.mode != PlaybackMode::Idle {
                let _ = self.events_tx.send(CoreEvent::PlayerState {
                    player: p.clone(),
                });
                Some(p)
            } else {
                None
            }
        })
    }

    fn get_cache_webp(&self, cache_uri: &str) -> Option<Vec<u8>> {
        self.ram.get_webp(cache_uri)
    }

    fn health_info(&self) -> HealthSnapshot {
        HealthSnapshot {
            protocol_version: 1,
            cast_owner: CastOwner::Shell,
            ..Default::default()
        }
    }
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

fn remote_dist_path() -> PathBuf {
    let linux = PathBuf::from("/mnt/c/Users/hanzh/teamwork_projects/tvos-client/apps/phone-remote/dist");
    if linux.exists() {
        linux
    } else {
        PathBuf::from(r"C:\Users\hanzh\teamwork_projects\tvos-client\apps\phone-remote\dist")
    }
}

#[tokio::test]
async fn http_endpoints_and_static_headers_work() {
    let tmp = std::env::temp_dir().join(format!("tvos-server-http-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let backend = Arc::new(MockBackend::new(tmp.clone()));
    let dist = remote_dist_path();

    let srv = start_server(
        backend,
        ServerConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            remote_dist: Some(dist.clone()),
            playback_tick_interval: Duration::from_secs(60),
            ..Default::default()
        },
    )
    .await
    .expect("start server");

    let addr = srv.local_addr();

    // 1. GET /health
    let (status, headers, body) = http_get(addr, "/health").await;
    assert_eq!(status, 200);
    assert_eq!(header_val(&headers, "access-control-allow-origin"), Some("*"));
    let health_json: serde_json::Value = serde_json::from_slice(&body).expect("health json");
    assert_eq!(health_json["status"], "ok");
    assert_eq!(health_json["protocolVersion"], 1);
    assert_eq!(health_json["castOwner"], "shell");
    assert!(health_json["rssBytes"].is_u64());

    // 2. GET /cache/logo/ch_stb -> WebP from RamStore
    let (status, headers, body) = http_get(addr, "/cache/logo/ch_stb").await;
    assert_eq!(status, 200);
    assert_eq!(header_val(&headers, "content-type"), Some("image/webp"));
    assert_eq!(header_val(&headers, "access-control-allow-origin"), Some("*"));
    assert_eq!(&body[..4], b"RIFF");

    // 3. GET /cache/poster/uncached_item -> deterministic SVG placeholder
    let (status, headers, body) = http_get(addr, "/cache/poster/uncached_item").await;
    assert_eq!(status, 200);
    assert_eq!(
        header_val(&headers, "content-type"),
        Some("image/svg+xml; charset=utf-8")
    );
    assert_eq!(header_val(&headers, "access-control-allow-origin"), Some("*"));
    let svg_str = String::from_utf8(body).expect("svg utf8");
    assert!(svg_str.contains("<svg") && svg_str.contains("UNCACHED"));

    // 4. GET / and /sw.js from phone-remote/dist
    if dist.exists() {
        let (status, headers, body) = http_get(addr, "/").await;
        assert_eq!(status, 200);
        let html = String::from_utf8_lossy(&body);
        assert!(html.contains("<html") || html.contains("<!doctype") || html.contains("<!DOCTYPE"));
        assert_eq!(header_val(&headers, "access-control-allow-origin"), Some("*"));

        let (sw_status, sw_headers, _) = http_get(addr, "/sw.js").await;
        assert_eq!(sw_status, 200);
        assert_eq!(header_val(&sw_headers, "cache-control"), Some("no-cache"));
        assert_eq!(header_val(&sw_headers, "access-control-allow-origin"), Some("*"));
    }

    srv.shutdown().await;
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn ws_connect_invalid_speed_preserves_txid_and_preview_is_per_client() {
    let tmp = std::env::temp_dir().join(format!("tvos-server-ws-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let backend = Arc::new(MockBackend::new(tmp.clone()));

    let srv = start_server(
        Arc::clone(&backend) as Arc<dyn CoreBackend>,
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
    let (mut ws_a, _) = connect_async(&ws_url).await.expect("connect client A");
    let (mut ws_b, _) = connect_async(&ws_url).await.expect("connect client B");

    // Client A receives initial 6 events (WELCOME, SYSTEM_STATE, CAST_STATE, QUICK_RESUME_LIST, ONBOARDING_STATE, EPG_SLICE)
    let mut initial_types = Vec::new();
    for _ in 0..6 {
        let msg = ws_a.next().await.expect("ws_a msg").expect("ws_a ok");
        let txt = msg.into_text().expect("text");
        let ev: CoreEvent = serde_json::from_str(&txt).expect("parse CoreEvent");
        let tag = match &ev {
            CoreEvent::Welcome { protocol_version, .. } => {
                assert_eq!(*protocol_version, 1);
                "WELCOME"
            }
            CoreEvent::SystemState { .. } => "SYSTEM_STATE",
            CoreEvent::CastState { .. } => "CAST_STATE",
            CoreEvent::QuickResumeList { .. } => "QUICK_RESUME_LIST",
            CoreEvent::OnboardingState { .. } => "ONBOARDING_STATE",
            CoreEvent::EpgSlice { .. } => "EPG_SLICE",
            other => panic!("unexpected initial event: {other:?}"),
        };
        initial_types.push(tag);
    }
    assert_eq!(
        initial_types,
        vec![
            "WELCOME",
            "SYSTEM_STATE",
            "CAST_STATE",
            "QUICK_RESUME_LIST",
            "ONBOARDING_STATE",
            "EPG_SLICE"
        ]
    );

    // Drain initial 6 events on Client B
    for _ in 0..6 {
        let _ = ws_b.next().await.expect("ws_b initial");
    }

    // Send PLAY_CHANNEL txId=5 on Client A
    ws_a.send(Message::Text(
        r#"{"type":"PLAY_CHANNEL","txId":5,"channelId":"ch_stb"}"#.into(),
    ))
    .await
    .expect("send play");

    let play_ev: CoreEvent = serde_json::from_str(
        &ws_a.next().await.unwrap().unwrap().into_text().unwrap(),
    )
    .unwrap();
    match play_ev {
        CoreEvent::PlayerState { player } => {
            assert_eq!(player.last_ack_tx_id, 5);
            assert_eq!(player.drm_protected, Some(true));
        }
        other => panic!("expected PLAYER_STATE, got {other:?}"),
    }
    let _ = ws_b.next().await; // consume broadcast PLAYER_STATE on B

    // Send invalid SET_SPEED { txId: 77, speed: 3.5 } -> COMMAND_ERROR preserving txId=77, lastAckTxId stays 5
    ws_a.send(Message::Text(
        r#"{"type":"SET_SPEED","txId":77,"speed":3.5}"#.into(),
    ))
    .await
    .expect("send invalid speed");

    let err_ev: CoreEvent = serde_json::from_str(
        &ws_a.next().await.unwrap().unwrap().into_text().unwrap(),
    )
    .unwrap();
    assert_eq!(
        err_ev,
        CoreEvent::CommandError {
            tx_id: 77,
            code: CommandErrorCode::InvalidCommand,
            message: match &err_ev {
                CoreEvent::CommandError { message, .. } => message.clone(),
                _ => String::new(),
            },
        }
    );
    assert_eq!(backend.player.lock().unwrap().last_ack_tx_id, 5);

    // Enable preview stream ONLY on Client A
    ws_a.send(Message::Text(
        r#"{"type":"SET_PREVIEW_STREAM","enabled":true,"fps":10}"#.into(),
    ))
    .await
    .expect("enable preview on A");

    let bin_msg = tokio::time::timeout(Duration::from_secs(2), ws_a.next())
        .await
        .expect("timeout waiting preview")
        .expect("ws_a stream")
        .expect("ws_a ok");
    let frame = decode_preview_frame(&bin_msg.into_data()).expect("decode 0x02 frame");
    assert!(frame.drm_masked);
    assert_eq!(frame.jpeg, vec![0xFF, 0xD8, 0xFF, 0xD9]);

    // Client B must NOT receive any 0x02 binary preview frame
    let b_poll = tokio::time::timeout(Duration::from_millis(250), ws_b.next()).await;
    assert!(b_poll.is_err(), "Client B should not receive preview frames");

    // Disable preview on Client A and send 0x01 TOUCH_DELTA tap
    ws_a.send(Message::Text(
        r#"{"type":"SET_PREVIEW_STREAM","enabled":false}"#.into(),
    ))
    .await
    .expect("disable preview");
    // Drain any in-flight 0x02 binary preview frames queued before disable took effect.
    while let Ok(Some(Ok(Message::Binary(_)))) =
        tokio::time::timeout(Duration::from_millis(40), ws_a.next()).await
    {}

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
        .expect("send 0x01 tap");

    // Verify handle_touch_delta received NavigationKey::Ok and NO KEY_INPUT echo was sent on /ws
    let a_msg = tokio::time::timeout(Duration::from_millis(150), ws_a.next()).await;
    assert!(
        a_msg.is_err(),
        "ws_a must not receive KEY_INPUT echo from 0x01 TOUCH_DELTA, got {a_msg:?}"
    );
    let b_msg = tokio::time::timeout(Duration::from_millis(150), ws_b.next()).await;
    assert!(
        b_msg.is_err(),
        "ws_b must not receive KEY_INPUT echo from 0x01 TOUCH_DELTA, got {b_msg:?}"
    );
    assert_eq!(
        *backend.touch_keys.lock().unwrap(),
        vec![NavigationKey::Ok]
    );

    srv.shutdown().await;
    let _ = std::fs::remove_dir_all(&tmp);
}

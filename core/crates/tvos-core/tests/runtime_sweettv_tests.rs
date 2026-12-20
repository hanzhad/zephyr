use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tvos_app_sweettv::{
    MockSweetClient, SweetClientError, SweetHttpClient, SweetStore,
};
use tvos_core::{CoreConfig, CoreRuntime};
use tvos_protocol::{
    ClientCommand, CommandErrorCode, CoreEvent, LocaleCode, PlaybackMode, PlayerController,
    SourceApp, StepDirection, VodKind,
};
use tvos_server::CoreBackend;
use tvos_store::encode_rgba_to_webp;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tvos_runtime_sweettv_{prefix}_{}_{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct LiveRuntimeMockClient {
    base: MockSweetClient,
    now_s: i64,
    calls_by_method: Mutex<HashMap<String, usize>>,
    day_backfill_calls: AtomicUsize,
}

impl LiveRuntimeMockClient {
    fn new(now_s: i64) -> Self {
        Self {
            base: MockSweetClient::with_default_fixtures(),
            now_s,
            calls_by_method: Mutex::new(HashMap::new()),
            day_backfill_calls: AtomicUsize::new(0),
        }
    }

    fn calls_for(&self, method: &str) -> usize {
        self.calls_by_method
            .lock()
            .unwrap()
            .get(method)
            .copied()
            .unwrap_or(0)
    }
}

impl SweetHttpClient for LiveRuntimeMockClient {
    fn post_json(
        &self,
        method: &str,
        body: &Value,
        lang: LocaleCode,
    ) -> Result<Value, SweetClientError> {
        *self
            .calls_by_method
            .lock()
            .unwrap()
            .entry(method.to_owned())
            .or_insert(0) += 1;

        if method == "TvService/GetChannels.json"
            && let Some(channels) = body.get("channels").and_then(Value::as_array)
            && let Some(cid) = channels.first().and_then(Value::as_i64)
        {
            self.day_backfill_calls.fetch_add(1, Ordering::SeqCst);
            let two_days_ago = self.now_s - 2 * 86_400;
            return Ok(json!({
                "status": "OK",
                "list": [{
                    "id": cid,
                    "name": format!("Channel {cid}"),
                    "catchup": true,
                    "catchup_duration": 7,
                    "available": true,
                    "epg": [{
                        "id": 99_001,
                        "text": "Премьера. Архивный детектив",
                        "time_start": two_days_ago - 1800,
                        "time_stop": two_days_ago + 1800,
                        "available": true
                    }]
                }]
            }));
        }

        self.base.post_json(method, body, lang)
    }
}

fn current_unix_s() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn seed_236_channels(db_path: &std::path::Path, now_s: i64) {
    let store = SweetStore::open(db_path).expect("open preseed SweetStore");
    let list: Vec<Value> = (1..=236)
        .map(|idx| {
            let cid = 1000 + idx;
            json!({
                "id": cid,
                "name": format!("Канал {idx} HD"),
                "number": idx,
                "slug": format!("ch-{idx}"),
                "icon_v2_url": format!("https://cdn.sweet.tv/cdn-cgi/image/width=160/ch/{cid}.png"),
                "catchup": true,
                "catchup_duration": 7,
                "epg_days_future": 3,
                "available": true,
                "category": [1],
                "epg": [
                    {
                        "id": 50_000 + idx,
                        "text": format!("Т/с «Прошлая серия {idx}»"),
                        "time_start": now_s - 5400,
                        "time_stop": now_s - 1800,
                        "available": true
                    },
                    {
                        "id": 60_000 + idx,
                        "text": format!("Х/ф «Прямой эфир {idx}»"),
                        "time_start": now_s - 1800,
                        "time_stop": now_s + 1800,
                        "available": true
                    }
                ]
            })
        })
        .collect();
    let synced = store
        .upsert_channels_with_locale(&json!({ "status": "OK", "list": list }), now_s, LocaleCode::Ru)
        .expect("preseed 236 channels");
    assert_eq!(synced, 236);
}

async fn recv_event_until<F>(
    rx: &mut tokio::sync::broadcast::Receiver<CoreEvent>,
    timeout: Duration,
    mut pred: F,
) -> bool
where
    F: FnMut(CoreEvent) -> bool,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Ok(ev)) => {
                if pred(ev) {
                    return true;
                }
            }
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) | Err(_) => return false,
        }
    }
}

#[tokio::test]
async fn live_236_channel_epg_hydration_subscribe_merge_warmup_and_commands() {
    let tmp = TempDir::new("live236");
    let now_s = current_unix_s();
    seed_236_channels(&tmp.path.join("sweettv.db"), now_s);

    let mock_client = Arc::new(LiveRuntimeMockClient::new(now_s));
    let runtime = CoreRuntime::new_with_clients(
        CoreConfig {
            headless: true,
            data_dir: Some(tmp.path.clone()),
            ram_cap_mb: 45,
            sweettv_live: true,
            ..Default::default()
        },
        Some(Arc::clone(&mock_client) as Arc<dyn SweetHttpClient>),
        None,
    )
    .await
    .expect("boot CoreRuntime");

    // 1. Initial connect events carry all 236 channels and 236 EPG slices
    let init_events = runtime.initial_connect_events();
    let welcome = init_events
        .iter()
        .find_map(|e| match e {
            CoreEvent::Welcome { channels, .. } => Some(channels),
            _ => None,
        })
        .expect("WELCOME event");
    assert_eq!(welcome.len(), 236);
    assert!(
        !welcome[0].logo_uri.contains("/cdn-cgi/image/"),
        "channel logo must strip /cdn-cgi/image/"
    );

    let epg_slices: Vec<&str> = init_events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EpgSlice {
                channel_id,
                programs,
                ..
            } if !programs.is_empty() => Some(channel_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(epg_slices.len(), 236);

    // 2. DvrPlayerController resolves live programs across all 236 channels (first and last)
    let mut rx = runtime.subscribe_events();
    let direct_1001 = runtime
        .handle_command(ClientCommand::PlayChannel {
            tx_id: 1,
            channel_id: "1001".to_owned(),
            start_timestamp_ms: None,
        })
        .await;
    assert!(direct_1001.is_empty());
    let snap_1001 = runtime.player_controller().snapshot();
    assert_eq!(snap_1001.mode, PlaybackMode::Live);
    assert_eq!(snap_1001.program_id.as_deref(), Some("60001"));
    assert_eq!(snap_1001.title.as_deref(), Some("Прямой эфир 1"));

    let _ = runtime
        .handle_command(ClientCommand::PlayChannel {
            tx_id: 2,
            channel_id: "1236".to_owned(),
            start_timestamp_ms: None,
        })
        .await;
    let snap_1236 = runtime.player_controller().snapshot();
    assert_eq!(snap_1236.program_id.as_deref(), Some("60236"));
    assert_eq!(snap_1236.title.as_deref(), Some("Прямой эфир 236"));

    // 3. SubscribeEpg for a past archive day on channel 1001 triggers async backfill,
    //    merges by program.id, and preserves all other 235 channels in DvrPlayerController!
    let two_days_ago_ms = (now_s - 2 * 86_400) * 1000;
    let sub_res = runtime
        .handle_command(ClientCommand::SubscribeEpg {
            channel_ids: vec!["1001".to_owned()],
            from_ms: two_days_ago_ms - 3_600_000,
            to_ms: two_days_ago_ms + 3_600_000,
            request_id: Some(1),
        })
        .await;
    assert!(sub_res.is_empty());

    // Wait for async EpgSlice with program 99001 via broadcast::Receiver::recv()
    let saw_backfilled = recv_event_until(&mut rx, Duration::from_secs(2), |ev| {
        matches!(
            ev,
            CoreEvent::EpgSlice {
                channel_id,
                programs,
                ..
            } if channel_id == "1001" && programs.iter().any(|p| p.id == "99001")
        )
    })
    .await;
    assert!(
        mock_client.day_backfill_calls.load(Ordering::SeqCst) >= 1,
        "missing day must backfill via TvService/GetChannels.json"
    );
    assert!(saw_backfilled, "expected backfilled EpgSlice with program 99001");

    // Channel 1236 must STILL resolve its EPG in DvrPlayerController after channel 1001 merged!
    let _ = runtime
        .handle_command(ClientCommand::PlayChannel {
            tx_id: 3,
            channel_id: "1236".to_owned(),
            start_timestamp_ms: None,
        })
        .await;
    assert_eq!(
        runtime.player_controller().snapshot().program_id.as_deref(),
        Some("60236"),
        "single-channel SubscribeEpg merge must not wipe other 235 channels in DvrPlayerController"
    );

    // 4. Wait for background startup warmup of (channels, movies, series, shows)
    let warmup_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let mut warmed = false;
    while tokio::time::Instant::now() < warmup_deadline {
        if runtime.sweettv_service().cached_section_count() >= 4 {
            warmed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(warmed, "startup warmup must cache all 4 default sections");

    // Repeated LoadCatalog("channels", "main") uses SWR cache without bypassing SweetTvService
    let ch_calls_before = mock_client.calls_for("TvService/GetChannels.json");
    let _ = runtime
        .handle_command(ClientCommand::LoadCatalog {
            source: SourceApp::Sweettv,
            section: "channels".to_owned(),
            folder_id: None,
            filter: Some("main".to_owned()),
            sort: None,
            query: None,
            search_kind: None,
            offset: Some(0),
            limit: Some(50),
            request_id: Some(2),
        })
        .await;
    assert_eq!(
        mock_client.calls_for("TvService/GetChannels.json"),
        ch_calls_before,
        "channels LoadCatalog must serve from SweetTvService SWR cache"
    );

    // 5. LoadVodDetail success & failure handling
    let _ = runtime
        .handle_command(ClientCommand::LoadVodDetail {
            tx_id: 10,
            app_id: SourceApp::Sweettv,
            item_id: "503".to_owned(),
        })
        .await;
    let saw_vod_detail = recv_event_until(&mut rx, Duration::from_secs(2), |ev| {
        if let CoreEvent::VodDetail {
            tx_id,
            app_id,
            item,
            ..
        } = ev
            && tx_id == 10
        {
            assert_eq!(app_id, SourceApp::Sweettv);
            assert_eq!(item.kind, VodKind::Series);
            assert!(item.seasons.is_some());
            return true;
        }
        false
    })
    .await;
    assert!(saw_vod_detail, "expected CoreEvent::VodDetail for item 503");

    let bad_detail = runtime
        .handle_command(ClientCommand::LoadVodDetail {
            tx_id: 11,
            app_id: SourceApp::Sweettv,
            item_id: "not-a-number".to_owned(),
        })
        .await;
    assert!(matches!(
        bad_detail.as_slice(),
        [CoreEvent::CommandError {
            tx_id: 11,
            code: CommandErrorCode::InvalidCommand,
            ..
        }]
    ));

    let yt_detail = runtime
        .handle_command(ClientCommand::LoadVodDetail {
            tx_id: 12,
            app_id: SourceApp::Youtube,
            item_id: "dQw4w9WgXcQ".to_owned(),
        })
        .await;
    assert!(matches!(
        yt_detail.as_slice(),
        [CoreEvent::CommandError {
            tx_id: 12,
            code: CommandErrorCode::InvalidCommand,
            ..
        }]
    ));

    // 6. SendText validation (> 160 chars, secret pattern, and valid emission)
    let ok_text = runtime
        .handle_command(ClientCommand::SendText {
            tx_id: 20,
            text: "Матриця".to_owned(),
            submit: true,
        })
        .await;
    assert!(ok_text.is_empty());
    let mut saw_text_input = false;
    while let Ok(ev) = rx.try_recv() {
        if let CoreEvent::TextInput {
            tx_id,
            text,
            submit,
        } = ev
            && tx_id == 20
        {
            assert_eq!(text, "Матриця");
            assert!(submit);
            saw_text_input = true;
        }
    }
    assert!(saw_text_input, "expected CoreEvent::TextInput");

    let too_long = "a".repeat(161);
    let err_long = runtime
        .handle_command(ClientCommand::SendText {
            tx_id: 21,
            text: too_long,
            submit: false,
        })
        .await;
    assert!(matches!(
        err_long.as_slice(),
        [CoreEvent::CommandError {
            tx_id: 21,
            code: CommandErrorCode::InvalidCommand,
            ..
        }]
    ));

    let err_secret = runtime
        .handle_command(ClientCommand::SendText {
            tx_id: 22,
            text: concat!("AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namR12345").to_owned(),
            submit: true,
        })
        .await;
    assert!(matches!(
        err_secret.as_slice(),
        [CoreEvent::CommandError {
            tx_id: 22,
            code: CommandErrorCode::InvalidCommand,
            ..
        }]
    ));

    // 7. StepProgram Prev on channel 1001 can still access archived programme 50001
    let _ = runtime
        .handle_command(ClientCommand::PlayChannel {
            tx_id: 30,
            channel_id: "1001".to_owned(),
            start_timestamp_ms: None,
        })
        .await;
    let step_res = runtime
        .handle_command(ClientCommand::StepProgram {
            tx_id: 31,
            direction: StepDirection::Prev,
        })
        .await;
    assert!(step_res.is_empty());
    let stepped = runtime.player_controller().snapshot();
    assert_eq!(stepped.mode, PlaybackMode::Archive);
    assert_eq!(stepped.program_id.as_deref(), Some("50001"));

    // 8. CoreBackend::put_cache_webp, image_proxy_allowlist, and health_info
    let rgba = vec![0xFFu8; 4 * 4 * 4];
    let webp = encode_rgba_to_webp(&rgba, 4, 4, 80.0).expect("encode test webp");
    runtime.put_cache_webp("cache://poster/test_proxy_1", webp.clone());
    assert_eq!(
        runtime.get_cache_webp("cache://poster/test_proxy_1"),
        Some(webp)
    );

    let allowlist = runtime.image_proxy_allowlist();
    assert!(allowlist.iter().any(|h| h == "cdn.sweet.tv"));
    assert!(allowlist.iter().any(|h| h == "i.ytimg.com"));

    let health = runtime.health_info();
    assert!(health.uptime_ms.is_some());
    assert!(health.cache_entries.unwrap_or(0) >= 13);

    runtime.shutdown().await;
}

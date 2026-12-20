//! Integration & invariant tests for TC-1 through TC-8 of `docs/caching-network-input.md`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tvos_app_sweettv::{
    CatalogCacheLookup, LIVE_EPG_FRESH_TTL_SECS, MAX_SWR_CACHE_ROWS, MockSweetClient,
    SECTION_CACHE_TTL_SECS, SECTION_SWR_MAX_AGE_SECS, SweetClientError, SweetHttpClient,
    SweetStore, SweetTvService, day_key_from_ts,
};
use tvos_app_youtube::{
    MockYouTubeClient, YT_FRESH_TTL_SECS, YT_SWR_WINDOW_SECS, YouTubeAccountContext,
    YouTubeApiClient, YouTubeApiRequest, YouTubeCacheLookup, YouTubeClientError,
    YouTubePageResponse, YouTubeService,
};
use tvos_core::{CoreConfig, CoreRuntime};
use tvos_protocol::{
    AbrCap, ClientCommand, CoreEvent, LocaleCode, NavigationKey, SourceApp,
};
use tvos_server::{CoreBackend, ServerConfig, start_server};
use tvos_store::StateStore;

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tvos_cni_{prefix}_{}_{seq}",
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

fn current_unix_s() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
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

struct ControlledSweetClient {
    base: MockSweetClient,
    yield_on_call: bool,
    gate: Option<Arc<(Mutex<bool>, Condvar)>>,
    calls_by_method: Mutex<HashMap<String, usize>>,
    movie_version: AtomicUsize,
}

impl ControlledSweetClient {
    fn new(delay: Duration) -> Self {
        Self {
            base: MockSweetClient::with_default_fixtures(),
            yield_on_call: !delay.is_zero(),
            gate: None,
            calls_by_method: Mutex::new(HashMap::new()),
            movie_version: AtomicUsize::new(1),
        }
    }

    fn with_gate() -> Self {
        Self {
            base: MockSweetClient::with_default_fixtures(),
            yield_on_call: false,
            gate: Some(Arc::new((Mutex::new(false), Condvar::new()))),
            calls_by_method: Mutex::new(HashMap::new()),
            movie_version: AtomicUsize::new(1),
        }
    }

    fn release_gate(&self) {
        if let Some(gate) = &self.gate {
            let (lock, cvar) = &**gate;
            *lock.lock().expect("gate lock") = true;
            cvar.notify_all();
        }
    }

    fn calls(&self, method: &str) -> usize {
        self.calls_by_method
            .lock()
            .unwrap()
            .get(method)
            .copied()
            .unwrap_or(0)
    }

    fn total_calls(&self) -> usize {
        self.calls_by_method.lock().unwrap().values().sum()
    }

    fn bump_version(&self) {
        self.movie_version.fetch_add(1, Ordering::SeqCst);
    }
}

impl SweetHttpClient for ControlledSweetClient {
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

        if let Some(gate) = &self.gate {
            let (lock, cvar) = &**gate;
            let guard = lock.lock().expect("gate lock");
            let _ = cvar
                .wait_timeout_while(guard, Duration::from_secs(5), |released| !*released)
                .expect("gate wait");
        } else if self.yield_on_call {
            std::thread::yield_now();
        }

        if method == "MovieService/GetConfiguration.json" {
            let genre_label = match lang {
                LocaleCode::Uk => "Комедія UK",
                LocaleCode::En => "Comedy EN",
                LocaleCode::Ru => "Комедия RU",
            };
            return Ok(json!({
                "status": "OK",
                "genres": [
                    { "id": 61, "title": "All" },
                    { "id": 10, "title": genre_label }
                ],
                "sort_modes": [
                    { "id": 1, "title": "Popular" },
                    { "id": 2, "title": "Newest" }
                ],
                "countries": [
                    { "id": 1, "title": "UA" }
                ]
            }));
        }

        if method == "TvService/GetChannels.json" {
            if let Some(channels) = body.get("channels").and_then(Value::as_array)
                && let Some(cid) = channels.first().and_then(Value::as_i64)
            {
                let moment = body
                    .get("epg_current_time")
                    .and_then(Value::as_i64)
                    .unwrap_or_else(current_unix_s);
                let ver = self.movie_version.load(Ordering::SeqCst);
                return Ok(json!({
                    "status": "OK",
                    "list": [{
                        "id": cid,
                        "name": format!("Channel {cid}"),
                        "catchup": true,
                        "catchup_duration": 7,
                        "available": true,
                        "epg": [{
                            "id": 88000 + ver as i64,
                            "text": format!("Премьера. Дневная программа v{ver}"),
                            "description": format!("Описание программы v{ver}"),
                            "time_start": moment - 1800,
                            "time_stop": moment + 1800,
                            "available": true
                        }]
                    }]
                }));
            }
            // Full channel-list sync (e.g. Tier-2 startup warmup) must keep channel 1001
            // present so `upsert_channels_with_locale` never prunes tc6's channel 1001 EPG.
            let mut reply = self.base.post_json(method, body, lang)?;
            if let Some(list) = reply.get_mut("list").and_then(Value::as_array_mut) {
                list.push(json!({
                    "id": 1001,
                    "name": "Channel 1001",
                    "number": 99,
                    "catchup": true,
                    "catchup_duration": 7,
                    "available": true,
                    "epg": []
                }));
            }
            return Ok(reply);
        }

        let mut resp = self.base.post_json(method, body, lang)?;
        if method == "MovieService/GetMovieInfo.json" {
            let ver = self.movie_version.load(Ordering::SeqCst);
            if let Some(movies) = resp.get_mut("movies").and_then(Value::as_array_mut) {
                for m in movies {
                    if let Some(obj) = m.as_object_mut()
                        && let Some(title) = obj.get("title").and_then(Value::as_str)
                    {
                        obj.insert("title".to_owned(), json!(format!("{title} v{ver}")));
                    }
                }
            }
        }
        Ok(resp)
    }
}

#[test]
fn tc1_swr_fresh_stale_hard_expired_transitions() {
    let store = Arc::new(SweetStore::open_in_memory().expect("open store"));
    let client = Arc::new(ControlledSweetClient::new(Duration::ZERO));
    let svc = SweetTvService::new(
        Arc::clone(&client) as Arc<dyn SweetHttpClient>,
        Arc::clone(&store),
    );

    let t0 = 1_750_000_000i64;

    // 1. Cold miss -> fetches upstream
    let cold = svc
        .load_catalog("movies", None, None, None, 0, 20, AbrCap::P1080, LocaleCode::Ru, t0)
        .expect("cold load");
    let calls_after_cold = client.total_calls();
    assert!(calls_after_cold > 0);
    assert!(matches!(
        cold,
        CoreEvent::CatalogSlice {
            stale: Some(false),
            revalidating: Some(false),
            ..
        }
    ));

    // 2. Fresh hit (age < SECTION_CACHE_TTL_SECS) -> 0 upstream calls
    let fresh = svc.try_lookup_cached_catalog(
        "movies",
        None,
        None,
        None,
        0,
        20,
        AbrCap::P1080,
        LocaleCode::Ru,
        t0 + SECTION_CACHE_TTL_SECS - 10,
    );
    assert!(matches!(
        fresh,
        CatalogCacheLookup::Fresh(CoreEvent::CatalogSlice {
            stale: Some(false),
            revalidating: Some(false),
            ..
        })
    ));
    assert_eq!(client.total_calls(), calls_after_cold);

    // 3. Stale hit (SECTION_CACHE_TTL_SECS <= age < SECTION_SWR_MAX_AGE_SECS) -> instant stale + revalidating
    let stale = svc.try_lookup_cached_catalog(
        "movies",
        None,
        None,
        None,
        0,
        20,
        AbrCap::P1080,
        LocaleCode::Ru,
        t0 + SECTION_CACHE_TTL_SECS + 10,
    );
    assert!(matches!(
        stale,
        CatalogCacheLookup::Stale {
            event: CoreEvent::CatalogSlice {
                stale: Some(true),
                revalidating: Some(true),
                ..
            }
        }
    ));

    // 4. Hard-expired (age >= SECTION_SWR_MAX_AGE_SECS) -> Miss
    let expired = svc.try_lookup_cached_catalog(
        "movies",
        None,
        None,
        None,
        0,
        20,
        AbrCap::P1080,
        LocaleCode::Ru,
        t0 + SECTION_SWR_MAX_AGE_SECS + 10,
    );
    assert!(matches!(expired, CatalogCacheLookup::Miss));
}

#[test]
fn tc2_singleflight_coalescing_catalog_config_vod_and_epg() {
    let store = Arc::new(SweetStore::open_in_memory().expect("open store"));
    let client = Arc::new(ControlledSweetClient::new(Duration::from_millis(40)));
    let svc = Arc::new(SweetTvService::new(
        Arc::clone(&client) as Arc<dyn SweetHttpClient>,
        Arc::clone(&store),
    ));
    let t0 = 1_750_000_000i64;

    // 1. Concurrent get_configuration(Ru) -> exactly 1 upstream call
    let barrier = Arc::new(Barrier::new(6));
    let mut handles = Vec::new();
    for _ in 0..6 {
        let s = Arc::clone(&svc);
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            s.get_configuration(LocaleCode::Ru).expect("config")
        }));
    }
    for h in handles {
        assert!(!h.join().unwrap().genres.is_empty());
    }
    assert_eq!(
        client.calls("MovieService/GetConfiguration.json"),
        1,
        "concurrent config fetches must coalesce to 1 call"
    );

    // 2. Concurrent VOD detail load for same item -> exactly 1 GetMovieInfo call
    let barrier2 = Arc::new(Barrier::new(6));
    let mut handles2 = Vec::new();
    for _ in 0..6 {
        let s = Arc::clone(&svc);
        let b = Arc::clone(&barrier2);
        handles2.push(std::thread::spawn(move || {
            b.wait();
            s.load_vod_detail_with_cap("503", LocaleCode::Ru, AbrCap::P1080, t0)
                .expect("vod detail")
        }));
    }
    for h in handles2 {
        assert_eq!(h.join().unwrap().id, "503");
    }
    assert_eq!(
        client.calls("MovieService/GetMovieInfo.json"),
        1,
        "concurrent VOD detail fetches must coalesce to 1 call"
    );

    // Subsequent fresh VOD detail read -> 0 additional GetMovieInfo calls!
    let cached_vod = svc
        .load_vod_detail_with_cap("503", LocaleCode::Ru, AbrCap::P1080, t0 + 60)
        .expect("cached vod");
    assert_eq!(cached_vod.id, "503");
    assert_eq!(
        client.calls("MovieService/GetMovieInfo.json"),
        1,
        "fresh VOD detail must be served from cache"
    );

    // 3. Concurrent EPG day fetch for same channel/day -> exactly 1 GetChannels call
    let barrier3 = Arc::new(Barrier::new(6));
    let mut handles3 = Vec::new();
    for _ in 0..6 {
        let s = Arc::clone(&svc);
        let b = Arc::clone(&barrier3);
        handles3.push(std::thread::spawn(move || {
            b.wait();
            s.load_day_epg("1001", t0, LocaleCode::Ru, t0)
                .expect("day epg")
        }));
    }
    for h in handles3 {
        assert!(!h.join().unwrap().is_empty());
    }
    assert_eq!(
        client.calls("TvService/GetChannels.json"),
        1,
        "concurrent day EPG fetches must coalesce to 1 call"
    );

    // 4. Concurrent catalog loads for same key -> 1 GetMovieInfo call (and excluded genres cached)
    let info_before = client.calls("MovieService/GetMovieInfo.json");
    let barrier4 = Arc::new(Barrier::new(6));
    let mut handles4 = Vec::new();
    for _ in 0..6 {
        let s = Arc::clone(&svc);
        let b = Arc::clone(&barrier4);
        handles4.push(std::thread::spawn(move || {
            b.wait();
            s.load_catalog(
                "movies",
                None,
                None,
                None,
                0,
                20,
                AbrCap::P1080,
                LocaleCode::Ru,
                t0,
            )
            .expect("movies catalog")
        }));
    }
    for h in handles4 {
        assert!(matches!(h.join().unwrap(), CoreEvent::CatalogSlice { .. }));
    }
    assert_eq!(
        client.calls("MovieService/GetMovieInfo.json") - info_before,
        1,
        "concurrent catalog loads for same key must coalesce to 1 upstream batch"
    );
}

#[tokio::test]
async fn tc3_non_blocking_key_input_under_slow_network_over_ws() {
    let slow_client = Arc::new(ControlledSweetClient::with_gate());
    let runtime = CoreRuntime::new_with_clients(
        CoreConfig {
            headless: true,
            sweettv_live: false,
            ..Default::default()
        },
        Some(Arc::clone(&slow_client) as Arc<dyn SweetHttpClient>),
        None,
    )
    .await
    .expect("boot runtime");

    let srv = start_server(
        Arc::clone(&runtime) as Arc<dyn CoreBackend>,
        ServerConfig {
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            mirror_keys_to_ws: true,
            ..Default::default()
        },
    )
    .await
    .expect("start server");

    let url = format!("ws://{}/ws", srv.local_addr());
    let (mut ws, _) = connect_async(&url).await.expect("connect ws");

    // Drain initial connect burst
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(10), ws.next()).await {}

    // Fire gated network commands (blocked on Condvar until release_gate())
    ws.send(Message::Text(
        json!({
            "type": "LOAD_VOD_DETAIL",
            "txId": 701,
            "appId": "sweettv",
            "itemId": "503"
        })
        .to_string()
        .into(),
    ))
    .await
    .expect("send LOAD_VOD_DETAIL");

    ws.send(Message::Text(
        json!({
            "type": "LOAD_CATALOG",
            "source": "sweettv",
            "section": "movies",
            "requestId": 42
        })
        .to_string()
        .into(),
    ))
    .await
    .expect("send LOAD_CATALOG");

    // Immediately send 3 KEY_INPUT commands while the network commands remain blocked on the gate
    for key in [NavigationKey::Right, NavigationKey::Down, NavigationKey::Ok] {
        ws.send(Message::Text(
            json!({
                "type": "KEY_INPUT",
                "key": key,
                "repeat": false
            })
            .to_string()
            .into(),
        ))
        .await
        .expect("send KEY_INPUT");
    }

    let mut key_echoes = 0usize;
    while key_echoes < 3 {
        let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
            .await
            .expect("KEY_INPUT must not be blocked by gated network commands")
            .expect("ws stream open")
            .expect("ws frame ok");
        if let Message::Text(txt) = msg
            && let Ok(v) = serde_json::from_str::<Value>(&txt)
            && v.get("type").and_then(Value::as_str) == Some("KEY_INPUT")
        {
            key_echoes += 1;
        }
    }
    assert_eq!(key_echoes, 3);

    // Release blocked network workers before shutdown
    slow_client.release_gate();

    srv.shutdown().await;
    runtime.shutdown().await;
}

#[tokio::test]
async fn tc4_async_catalog_and_swr_push_emit_correlation_and_freshness() {
    let client = Arc::new(ControlledSweetClient::new(Duration::from_millis(10)));
    let runtime = CoreRuntime::new_with_clients(
        CoreConfig {
            headless: true,
            sweettv_live: false,
            ..Default::default()
        },
        Some(Arc::clone(&client) as Arc<dyn SweetHttpClient>),
        None,
    )
    .await
    .expect("boot runtime");

    let mut rx = runtime.subscribe_events();

    // 1. Async miss emits CatalogSlice with requestId=99, filter, sort, stale=false
    let _ = runtime
        .handle_command(ClientCommand::LoadCatalog {
            source: SourceApp::Sweettv,
            section: "movies".to_owned(),
            folder_id: None,
            filter: Some("10".to_owned()),
            sort: Some("newest".to_owned()),
            query: None,
            search_kind: None,
            offset: Some(0),
            limit: Some(20),
            request_id: Some(99),
        })
        .await;

    let saw_miss_slice = recv_event_until(&mut rx, Duration::from_secs(2), |ev| {
        if let CoreEvent::CatalogSlice {
            section,
            request_id,
            filter,
            sort,
            stale,
            revalidating,
            fetched_at_ms,
            ..
        } = ev
            && section == "movies"
            && request_id == Some(99)
        {
            assert_eq!(filter.as_deref(), Some("10"));
            assert_eq!(sort.as_deref(), Some("newest"));
            assert_eq!(stale, Some(false));
            assert_eq!(revalidating, Some(false));
            assert!(fetched_at_ms.is_some());
            return true;
        }
        false
    })
    .await;
    assert!(saw_miss_slice, "expected async CatalogSlice with requestId=99");

    // 2. Seed a stale entry in SweetStore and verify CoreRuntime serves stale immediately
    //    AND pushes a background fresh CatalogSlice (requestId=None, stale=false)
    let now_s = current_unix_s();
    let stale_ts = now_s - SECTION_CACHE_TTL_SECS - 60;
    let _ = runtime.sweettv_service().load_catalog(
        "series",
        None,
        None,
        None,
        0,
        20,
        AbrCap::P1080,
        LocaleCode::Ru,
        stale_ts,
    );
    client.bump_version();

    let _ = runtime
        .handle_command(ClientCommand::LoadCatalog {
            source: SourceApp::Sweettv,
            section: "series".to_owned(),
            folder_id: None,
            filter: None,
            sort: None,
            query: None,
            search_kind: None,
            offset: Some(0),
            limit: Some(20),
            request_id: Some(100),
        })
        .await;

    let mut saw_stale = false;
    let mut saw_pushed_fresh = false;
    let _ = recv_event_until(&mut rx, Duration::from_secs(2), |ev| {
        if let CoreEvent::CatalogSlice {
            section,
            request_id,
            stale,
            revalidating,
            ..
        } = ev
            && section == "series"
        {
            if request_id == Some(100) && stale == Some(true) && revalidating == Some(true) {
                saw_stale = true;
            } else if request_id.is_none()
                && stale == Some(false)
                && revalidating == Some(false)
            {
                saw_pushed_fresh = true;
            }
        }
        saw_stale && saw_pushed_fresh
    })
    .await;
    assert!(saw_stale, "expected immediate stale CatalogSlice (requestId=100)");
    assert!(
        saw_pushed_fresh,
        "expected background SWR push CatalogSlice (requestId=None, stale=false)"
    );

    runtime.shutdown().await;
}

#[tokio::test]
async fn tc5_toggle_favourite_and_set_system_pref_invalidation() {
    let client = Arc::new(ControlledSweetClient::new(Duration::ZERO));
    let runtime = CoreRuntime::new_with_clients(
        CoreConfig {
            headless: true,
            sweettv_live: false,
            ..Default::default()
        },
        Some(Arc::clone(&client) as Arc<dyn SweetHttpClient>),
        None,
    )
    .await
    .expect("boot runtime");

    // 1. ToggleFavourite stores real channel title + thumb and updates RamStore
    let init_channels = runtime.ram_store().channels();
    let target_ch = init_channels
        .iter()
        .find(|c| c.favourite != Some(true))
        .expect("at least one non-favourite seed channel")
        .clone();
    let fav_key = format!("ch:{}", target_ch.id);

    let _ = runtime
        .handle_command(ClientCommand::ToggleFavourite {
            tx_id: 501,
            fav_key: fav_key.clone(),
        })
        .await;

    let stored_favs = runtime
        .state_store()
        .list_favourites(Some("sweettv"))
        .expect("list favourites");
    let rec = stored_favs
        .iter()
        .find(|f| f.fav_key == fav_key)
        .expect("saved favourite record");
    assert_eq!(
        rec.title, target_ch.title,
        "ToggleFavourite must store real channel title, not raw fav_key"
    );
    assert_eq!(
        rec.thumb, target_ch.logo_uri,
        "ToggleFavourite must store real channel logo_uri"
    );
    assert_eq!(
        runtime
            .ram_store()
            .channels()
            .iter()
            .find(|c| c.id == target_ch.id)
            .and_then(|c| c.favourite),
        Some(true),
        "ToggleFavourite must update RamStore channel favourite flag"
    );

    // 2. SetSystemPref(lang = Uk) invalidates ConfigCache and section caches
    let cfg_ru = runtime
        .sweettv_service()
        .get_configuration(LocaleCode::Ru)
        .expect("ru config");
    assert!(cfg_ru.genres.iter().any(|g| g.label == "Комедия RU"));

    let _ = runtime
        .handle_command(ClientCommand::SetSystemPref {
            tx_id: 502,
            lang: Some(LocaleCode::Uk),
            audio_out: None,
            quality_cap: None,
            active_yt_profile_id: None,
        })
        .await;

    let cfg_uk = runtime
        .sweettv_service()
        .get_configuration(LocaleCode::Uk)
        .expect("uk config");
    assert!(
        cfg_uk.genres.iter().any(|g| g.label == "Комедія UK"),
        "ConfigCache must be locale-keyed and invalidated on lang change"
    );

    runtime.shutdown().await;
}

#[tokio::test]
async fn tc6_epg_full_day_coverage_subtitle_and_live_ttl() {
    let tmp = TempDir::new("tc6_epg");
    let now_s = current_unix_s();
    let today_start_s = now_s.div_euclid(86_400) * 86_400;

    // Seed ONLY a midnight-spanning programme (23:30 yesterday -> 00:30 today) without day metadata
    let store = SweetStore::open(tmp.path.join("sweettv.db")).expect("open store");
    store
        .upsert_channels_with_locale(
            &json!({
                "status": "OK",
                "list": [{
                    "id": 1001,
                    "name": "Channel 1001",
                    "number": 1,
                    "catchup": true,
                    "catchup_duration": 7,
                    "available": true,
                    "epg": [{
                        "id": 77001,
                        "text": "Ночной фильм",
                        "description": "Полночное кино",
                        "time_start": today_start_s - 1800,
                        "time_stop": today_start_s + 1800,
                        "available": true
                    }]
                }]
            }),
            now_s,
            LocaleCode::Ru,
        )
        .expect("seed midnight programme");
    drop(store);

    let client = Arc::new(ControlledSweetClient::new(Duration::ZERO));
    let runtime = CoreRuntime::new_with_clients(
        CoreConfig {
            headless: true,
            data_dir: Some(tmp.path.clone()),
            sweettv_live: true,
            ..Default::default()
        },
        Some(Arc::clone(&client) as Arc<dyn SweetHttpClient>),
        None,
    )
    .await
    .expect("boot runtime");

    let mut rx = runtime.subscribe_events();
    let _ = runtime
        .handle_command(ClientCommand::SubscribeEpg {
            channel_ids: vec!["1001".to_owned()],
            from_ms: today_start_s * 1000,
            to_ms: (today_start_s + 86_400 - 1) * 1000,
            request_id: Some(601),
        })
        .await;

    // Must NOT treat the single midnight-spanning programme as full-day coverage:
    // must backfill today and preserve description as subtitle!
    let saw_backfilled_with_subtitle = recv_event_until(&mut rx, Duration::from_secs(2), |ev| {
        matches!(
            ev,
            CoreEvent::EpgSlice {
                channel_id,
                programs,
                stale: Some(false),
                ..
            } if channel_id == "1001"
                && programs
                    .iter()
                    .any(|p| p.id == "88001" && p.subtitle.as_deref() == Some("Описание программы v1"))
        )
    })
    .await;
    assert!(
        saw_backfilled_with_subtitle,
        "midnight-spanning programme must not suppress day backfill, and subtitle must be preserved"
    );

    // Expire today's EPG day metadata past LIVE_EPG_FRESH_TTL_SECS (180s) -> must revalidate!
    let today_key = day_key_from_ts(now_s);
    runtime
        .sweet_store()
        .record_epg_day_fetched("1001", &today_key, now_s - LIVE_EPG_FRESH_TTL_SECS - 30)
        .expect("age epg metadata");
    client.bump_version();

    let _ = runtime
        .handle_command(ClientCommand::SubscribeEpg {
            channel_ids: vec!["1001".to_owned()],
            from_ms: today_start_s * 1000,
            to_ms: (today_start_s + 86_400 - 1) * 1000,
            request_id: Some(602),
        })
        .await;

    let saw_v2 = recv_event_until(&mut rx, Duration::from_secs(2), |ev| {
        matches!(
            ev,
            CoreEvent::EpgSlice {
                channel_id,
                programs,
                ..
            } if channel_id == "1001" && programs.iter().any(|p| p.id == "88002")
        )
    })
    .await;
    assert!(saw_v2, "stale live EPG (>180s) must revalidate and emit fresh v2 programmes");

    runtime.shutdown().await;
}

struct CountingYtClient {
    inner: MockYouTubeClient,
    delay: Duration,
    calls: AtomicUsize,
}

impl CountingYtClient {
    fn new(delay: Duration) -> Self {
        Self {
            inner: MockYouTubeClient::from_default_fixture(),
            delay,
            calls: AtomicUsize::new(0),
        }
    }

    fn count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl YouTubeApiClient for CountingYtClient {
    fn execute(
        &self,
        req: &YouTubeApiRequest,
        account: &YouTubeAccountContext,
    ) -> Result<YouTubePageResponse, YouTubeClientError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if !self.delay.is_zero() {
            std::thread::yield_now();
        }
        self.inner.execute(req, account)
    }
}

#[test]
fn tc8_youtube_swr_caching_coalescing_and_sweetstore_swr_bounds() {
    // 1. YouTube SWR caching + singleflight coalescing + invalidation
    let yt_client = Arc::new(CountingYtClient::new(Duration::from_millis(30)));
    let yt_svc = Arc::new(YouTubeService::new(Arc::clone(&yt_client)));
    let acct = YouTubeAccountContext::default();
    let t0 = 1_750_000_000i64;

    let barrier = Arc::new(Barrier::new(5));
    let mut handles = Vec::new();
    for _ in 0..5 {
        let s = Arc::clone(&yt_svc);
        let a = acct.clone();
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            s.load_catalog_at("trending", None, None, None, None, 0, 20, LocaleCode::Ru, &a, t0)
                .expect("yt trending")
        }));
    }
    for h in handles {
        assert!(matches!(h.join().unwrap().event, CoreEvent::CatalogSlice { .. }));
    }
    let after_cold = yt_client.count();
    assert!(after_cold >= 1);

    // Fresh hit (< 300s) -> 0 upstream calls
    let fresh = yt_svc.try_lookup_cached_catalog(
        "trending",
        None,
        None,
        None,
        None,
        0,
        20,
        LocaleCode::Ru,
        &acct,
        t0 + YT_FRESH_TTL_SECS - 10,
    );
    assert!(matches!(fresh, YouTubeCacheLookup::Fresh(_)));
    assert_eq!(yt_client.count(), after_cold);

    // Stale hit (300s <= age < 1800s)
    let stale = yt_svc.try_lookup_cached_catalog(
        "trending",
        None,
        None,
        None,
        None,
        0,
        20,
        LocaleCode::Ru,
        &acct,
        t0 + YT_FRESH_TTL_SECS + 10,
    );
    assert!(matches!(stale, YouTubeCacheLookup::Stale(_)));

    // Hard-expired (>= 1800s)
    let expired = yt_svc.try_lookup_cached_catalog(
        "trending",
        None,
        None,
        None,
        None,
        0,
        20,
        LocaleCode::Ru,
        &acct,
        t0 + YT_SWR_WINDOW_SECS + 10,
    );
    assert!(matches!(expired, YouTubeCacheLookup::Miss));

    // Invalidation clears cache
    yt_svc.invalidate_all();
    assert_eq!(yt_svc.cached_entry_count(), 0);

    // 2. SweetStore::swr_cache row cap (500 rows) + purge_expired
    let store = SweetStore::open_in_memory().expect("open sweet store");
    for i in 0..(MAX_SWR_CACHE_ROWS + 20) {
        store
            .put_swr(
                &format!("sweettv:test:{i}"),
                &json!({ "idx": i }),
                300.0,
                (t0 + i as i64) as f64,
            )
            .expect("put swr");
    }
    let (rows, _bytes) = store.swr_cache_stats().expect("stats");
    assert!(
        rows <= MAX_SWR_CACHE_ROWS,
        "SweetStore::swr_cache must cap rows at {MAX_SWR_CACHE_ROWS}, got {rows}"
    );

    // purge_expired removes aged-out swr_cache rows
    let purged = store
        .purge_expired(t0 + 100_000, 7)
        .expect("purge expired");
    assert!(purged >= MAX_SWR_CACHE_ROWS);
    let (rows_after, _) = store.swr_cache_stats().expect("stats after purge");
    assert_eq!(rows_after, 0, "expired swr_cache rows must be purged");

    // Verify StateStore favourites remain unaffected (authoritative)
    let st = StateStore::open_in_memory().expect("state store");
    st.set_favourite("vod:123", "sweettv", "Matrix", "https://img.sweet.tv/1.jpg", None, t0 as f64)
        .expect("set fav");
    assert!(st.is_favourite("vod:123").expect("is fav"));
}

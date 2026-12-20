use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tvos_app_sweettv::{
    MOVIE_INFO_CHUNK_SIZE, MockSweetClient, SweetClientError, SweetHttpClient, SweetStore,
    SweetTvService,
};
use tvos_protocol::{AbrCap, CoreEvent, LocaleCode, VodKind};

struct DynamicSeriesMock {
    series_ids: Vec<i64>,
    collection_ids: Vec<i64>,
    calls: Mutex<Vec<(String, Value)>>,
    movie_info_requests: Mutex<Vec<Vec<i64>>>,
    fail_on_detail: bool,
}

impl DynamicSeriesMock {
    fn new(series_ids: Vec<i64>, collection_ids: Vec<i64>) -> Self {
        Self {
            series_ids,
            collection_ids,
            calls: Mutex::new(Vec::new()),
            movie_info_requests: Mutex::new(Vec::new()),
            fail_on_detail: false,
        }
    }

    fn info_batches(&self) -> Vec<Vec<i64>> {
        self.movie_info_requests.lock().unwrap().clone()
    }
}

impl SweetHttpClient for DynamicSeriesMock {
    fn post_json(
        &self,
        method: &str,
        body: &Value,
        _lang: LocaleCode,
    ) -> Result<Value, SweetClientError> {
        self.calls
            .lock()
            .unwrap()
            .push((method.to_owned(), body.clone()));
        match method {
            "MovieService/GetConfiguration.json" => Ok(json!({
                "status": "OK",
                "genres": [
                    { "id": 1, "title": "Серіали" },
                    { "id": 10, "title": "Драма" },
                    { "id": 57, "title": "Ultra HD" }
                ],
                "sort_modes": [{ "id": 1, "title": "Популярні" }],
                "countries": [{ "id": 2, "title": "Україна" }]
            })),
            "MovieService/GetGenreMovies.json" => {
                let gid = body.get("genre_id").and_then(Value::as_i64).unwrap_or(0);
                if gid == 1 {
                    Ok(json!({ "status": "OK", "movies": self.series_ids }))
                } else {
                    Ok(json!({ "status": "OK", "movies": [] }))
                }
            }
            "MovieService/GetCollections.json" => {
                let t = body.get("type").and_then(Value::as_i64).unwrap_or(0);
                if t == 3 {
                    Ok(json!({
                        "status": "OK",
                        "collection": [
                            { "id": 301, "type": "Movie", "title": "Serial Picks", "id_list": self.collection_ids }
                        ]
                    }))
                } else {
                    Ok(json!({ "status": "OK", "collection": [] }))
                }
            }
            "MovieService/GetMovieInfo.json" => {
                let need_ext = body
                    .get("need_extended_info")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let ids: Vec<i64> = body
                    .get("movies")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                assert!(
                    ids.len() <= MOVIE_INFO_CHUNK_SIZE,
                    "chunk exceeded {}: {}",
                    MOVIE_INFO_CHUNK_SIZE,
                    ids.len()
                );
                if !need_ext {
                    assert_eq!(
                        body.get("limit").and_then(Value::as_u64),
                        Some(ids.len() as u64),
                        "chunk limit must equal chunk.len()"
                    );
                    assert_eq!(body.get("offset").and_then(Value::as_u64), Some(0));
                }
                self.movie_info_requests.lock().unwrap().push(ids.clone());

                if need_ext {
                    if self.fail_on_detail {
                        return Err(SweetClientError::Service("detail failed".to_owned()));
                    }
                    let movies: Vec<Value> = ids
                        .iter()
                        .map(|&id| {
                            json!({
                                "id": id,
                                "title": format!("Series #{id}"),
                                "description": format!("Full plot for {id}"),
                                "year": 2024,
                                "genres": [10],
                                "countries": [2],
                                "poster_url": format!("https://cdn.sweet.tv/images/{id}.jpg"),
                                "banner_url": format!("https://cdn.sweet.tv/cdn-cgi/image/width=1280/images/{id}_b.jpg"),
                                "available": true,
                                "playable_episode_ids": [id * 10 + 1, id * 10 + 3],
                                "seasons": [{
                                    "id": 1,
                                    "number": 1,
                                    "title": "Season 1",
                                    "episodes": [
                                        { "id": id * 10 + 1, "number": 1, "title": "Pilot", "duration": 2700, "available": true },
                                        { "id": id * 10 + 2, "number": 2, "title": "Episode 2", "duration": 2650, "available": true },
                                        { "id": id * 10 + 3, "number": 3, "title": "Coming Soon", "duration": 0, "available": true }
                                    ]
                                }]
                            })
                        })
                        .collect();
                    return Ok(json!({ "status": "OK", "movies": movies }));
                }

                // Summary response intentionally omits `seasons` AND omits genre `1` on most items
                let movies: Vec<Value> = ids
                    .iter()
                    .map(|&id| {
                        let mut obj = json!({
                            "id": id,
                            "title": format!("Series #{id}"),
                            "year": 2024,
                            "genres": if id % 3 == 0 { json!([10]) } else { json!([1, 10]) },
                            "poster_url": format!("https://cdn.sweet.tv/images/{id}.jpg"),
                            "available": true,
                            "seasons": []
                        });
                        if id % 5 == 0 {
                            obj.as_object_mut().unwrap().insert("is_serial".to_owned(), json!(true));
                        } else if id % 4 == 0 {
                            obj.as_object_mut().unwrap().insert("seasons_count".to_owned(), json!(2));
                        }
                        obj
                    })
                    .collect();
                Ok(json!({ "status": "OK", "movies": movies }))
            }
            _ => Err(SweetClientError::Service(format!("unexpected {method}"))),
        }
    }
}

#[test]
fn series_chunking_retention_without_seasons_and_lazy_vod_detail() {
    let series_ids: Vec<i64> = (1..=105).collect();
    let col_ids: Vec<i64> = (104..=120).collect(); // overlaps 104..=105, adds 106..=120 => 120 unique IDs
    let mock = DynamicSeriesMock::new(series_ids, col_ids);
    let store = Arc::new(SweetStore::open_in_memory().unwrap());
    let svc = SweetTvService::new(mock, Arc::clone(&store));

    // Request filtered/paged slice forcing all 3 chunks (50, 50, 20) via filter g:10
    let ev = svc
        .load_catalog(
            "series",
            Some("g:10"),
            None,
            None,
            0,
            50,
            AbrCap::P1080,
            LocaleCode::Uk,
            1_700_000_000,
        )
        .unwrap();

    let CoreEvent::CatalogSlice { items, total, .. } = ev else {
        panic!("expected CatalogSlice");
    };
    assert_eq!(total, 120);
    assert_eq!(items.len(), 50);
    for item in &items {
        assert_eq!(item.kind, VodKind::Series);
        // Summary grid cards must keep seasons = None (never Some(vec![]))
        assert!(item.seasons.is_none(), "summary card {} must have seasons=None", item.id);
    }

    let batches = svc.client().info_batches();
    assert_eq!(batches.len(), 3, "120 IDs must chunk into 3 batches of <= 50");
    assert_eq!(batches[0].len(), 50);
    assert_eq!(batches[1].len(), 50);
    assert_eq!(batches[2].len(), 20);

    // Ensure collection-only ID (110) is also present on page 3 (offset 100, limit 50)
    let page3 = svc
        .load_catalog(
            "series",
            Some("g:10"),
            None,
            None,
            100,
            50,
            AbrCap::P1080,
            LocaleCode::Uk,
            1_700_000_000,
        )
        .unwrap();
    let CoreEvent::CatalogSlice { items: p3_items, .. } = page3 else {
        panic!("expected CatalogSlice");
    };
    assert_eq!(p3_items.len(), 20);
    assert!(p3_items.iter().any(|it| it.id == "110" && it.kind == VodKind::Series));

    // Lazy VodDetail hydrates seasons & episodes (duration > 0, ignoring playable_episode_ids)
    let detail = svc
        .load_vod_detail_with_cap("110", LocaleCode::Uk, AbrCap::P1080, 1_700_000_010)
        .unwrap();
    assert_eq!(detail.kind, VodKind::Series);
    assert_eq!(
        detail.banner_uri.as_deref(),
        Some("https://cdn.sweet.tv/images/110_b.jpg")
    );
    let seasons = detail.seasons.expect("hydrated detail must have Some(seasons)");
    assert_eq!(seasons.len(), 1);
    assert_eq!(seasons[0].episodes.len(), 3);
    assert_eq!(seasons[0].episodes[0].id, "1101");
    assert_eq!(seasons[0].episodes[1].id, "1102");
    assert_eq!(seasons[0].episodes[2].coming_soon, Some(true));
}

#[test]
fn search_epg_record_populates_channel_id_and_start_ms() {
    let store = Arc::new(SweetStore::open_in_memory().unwrap());
    let svc = SweetTvService::new(MockSweetClient::with_default_fixtures(), store);
    let ev = svc
        .load_catalog(
            "search",
            None,
            None,
            Some("Вечірні"),
            0,
            20,
            AbrCap::P1080,
            LocaleCode::Uk,
            1_700_000_000,
        )
        .unwrap();
    let CoreEvent::CatalogSlice { items, .. } = ev else {
        panic!("expected CatalogSlice");
    };
    let epg_hit = items
        .iter()
        .find(|i| i.id == "9001")
        .expect("EpgRecord hit 9001");
    assert_eq!(epg_hit.kind, VodKind::ShowTv);
    assert_eq!(epg_hit.channel_id.as_deref(), Some("102"));
    assert_eq!(epg_hit.start_ms, Some(1_700_000_000_000));
    assert_eq!(
        epg_hit.poster_uri,
        "https://cdn.sweet.tv/images/epg/9001.jpg"
    );
}

#[test]
fn sweet_store_load_epg_window_hydrates_236_channels_with_locale_prefixes() {
    let store = SweetStore::open_in_memory().unwrap();
    let now_s = 1_700_100_000i64;
    let list: Vec<Value> = (1..=236)
        .map(|idx| {
            json!({
                "id": 1000 + idx,
                "name": format!("Channel {idx} HD"),
                "number": idx,
                "catchup": true,
                "catchup_duration": 7,
                "available": true,
                "category": [1],
                "epg": [
                    {
                        "id": format!("{}", 10_000 + idx),
                        "text": format!("Прем'єра. Х/ф «Шоу {idx}»"),
                        "time_start": now_s - 3600,
                        "time_stop": now_s + 1800,
                        "available": true,
                        "image_url": format!("https://cdn.sweet.tv/cdn-cgi/image/width=400/epg/{idx}.jpg")
                    },
                    {
                        "id": format!("{}", 20_000 + idx),
                        "text": format!("Анонс: Випуск {idx}"),
                        "time_start": now_s + 1800,
                        "time_stop": now_s + 5400,
                        "available": true
                    }
                ]
            })
        })
        .collect();

    let synced = store
        .upsert_channels_with_locale(&json!({ "status": "OK", "list": list }), now_s, LocaleCode::Uk)
        .unwrap();
    assert_eq!(synced, 236);

    let from_ms = (now_s - 7 * 86_400) * 1000;
    let to_ms = (now_s + 3 * 86_400) * 1000;
    let programs = store
        .load_epg_window(from_ms, to_ms, LocaleCode::Uk)
        .unwrap();
    assert_eq!(programs.len(), 236 * 2);

    let mut by_ch: HashMap<&str, usize> = HashMap::new();
    for p in &programs {
        *by_ch.entry(p.channel_id.as_str()).or_default() += 1;
        assert!(!p.title.starts_with("Прем'єра"));
        assert!(!p.title.starts_with("Анонс"));
        if let Some(ref uri) = p.poster_uri {
            assert!(!uri.contains("/cdn-cgi/image/"));
        }
    }
    assert_eq!(by_ch.len(), 236);
}

struct CountingMockClient {
    inner: MockSweetClient,
    calls: AtomicUsize,
    call_signal: (Mutex<usize>, Condvar),
}

impl CountingMockClient {
    fn new() -> Self {
        Self {
            inner: MockSweetClient::with_default_fixtures(),
            calls: AtomicUsize::new(0),
            call_signal: (Mutex::new(0), Condvar::new()),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn wait_for_calls_gt(&self, threshold: usize, timeout: Duration) -> bool {
        let (lock, cvar) = &self.call_signal;
        let guard = lock.lock().expect("call_signal lock");
        let (guard, _) = cvar
            .wait_timeout_while(guard, timeout, |count| *count <= threshold)
            .expect("call_signal wait");
        *guard > threshold
    }
}

impl SweetHttpClient for CountingMockClient {
    fn post_json(
        &self,
        method: &str,
        body: &Value,
        lang: LocaleCode,
    ) -> Result<Value, SweetClientError> {
        let next = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let (lock, cvar) = &self.call_signal;
        *lock.lock().expect("call_signal lock") = next;
        cvar.notify_all();
        self.inner.post_json(method, body, lang)
    }
}

#[test]
fn section_swr_and_in_memory_cache_serves_fresh_and_stale_windows() {
    let store = Arc::new(SweetStore::open_in_memory().unwrap());
    let svc = SweetTvService::new(CountingMockClient::new(), Arc::clone(&store));
    let t0 = 1_700_000_000i64;

    for sec in ["channels", "movies", "series", "shows"] {
        let ev = svc
            .load_catalog(sec, None, None, None, 0, 20, AbrCap::P1080, LocaleCode::Uk, t0)
            .unwrap();
        assert!(matches!(ev, CoreEvent::CatalogSlice { .. }));
    }
    let after_cold = svc.client().call_count();
    assert!(after_cold > 0);
    assert_eq!(svc.cached_section_count(), 4);

    // Within 300s fresh TTL: zero network calls for all 4 sections
    for sec in ["channels", "movies", "series", "shows"] {
        let ev = svc
            .load_catalog(
                sec,
                None,
                None,
                None,
                0,
                20,
                AbrCap::P1080,
                LocaleCode::Uk,
                t0 + 120,
            )
            .unwrap();
        assert!(matches!(ev, CoreEvent::CatalogSlice { .. }));
    }
    assert_eq!(
        svc.client().call_count(),
        after_cold,
        "fresh cache hits must make zero network calls"
    );

    // Fresh SweetTvService sharing the same SweetStore hits SQLite swr_cache without network calls
    let svc2 = SweetTvService::new(CountingMockClient::new(), Arc::clone(&store));
    let ev2 = svc2
        .load_catalog(
            "channels",
            None,
            None,
            None,
            0,
            20,
            AbrCap::P1080,
            LocaleCode::Uk,
            t0 + 150,
        )
        .unwrap();
    assert!(matches!(ev2, CoreEvent::CatalogSlice { .. }));
    assert_eq!(svc2.client().call_count(), 0, "SQLite SWR cache hit expected");

    // Stale window (600s <= age < 3600s): returns stale payload immediately and triggers background refresh
    let before_stale = svc2.client().call_count();
    let stale_ev = svc2
        .load_catalog(
            "movies",
            None,
            None,
            None,
            0,
            20,
            AbrCap::P1080,
            LocaleCode::Uk,
            t0 + 700,
        )
        .unwrap();
    assert!(matches!(stale_ev, CoreEvent::CatalogSlice { .. }));

    // Wait deterministically for background refresh via Condvar (0 sleeps)
    let refreshed = svc2
        .client()
        .wait_for_calls_gt(before_stale, Duration::from_secs(2));
    assert!(refreshed, "stale SWR hit must trigger background refresh");
}

#[test]
fn series_all_chip_sentinels_never_return_empty_and_share_warm_cache_key() {
    let store = Arc::new(SweetStore::open_in_memory().expect("open store"));
    let svc = SweetTvService::new(CountingMockClient::new(), Arc::clone(&store));
    let t0 = 1_750_000_000i64;

    // Warm default series catalog with filter = None
    let base_ev = svc
        .load_catalog(
            "series",
            None,
            None,
            None,
            0,
            20,
            AbrCap::P1080,
            LocaleCode::Ru,
            t0,
        )
        .expect("series default");
    let base_count = match base_ev {
        CoreEvent::CatalogSlice { items, .. } => items.len(),
        other => panic!("expected CatalogSlice, got {other:?}"),
    };
    assert!(base_count > 0, "default series catalog must be non-empty");
    let calls_after_warm = svc.client().call_count();

    // Every "all" sentinel filter ("", "all", "0", "1", "g:1", "61", "g:61") must
    // return the full series list AND hit the warm cache with 0 extra upstream calls!
    for sentinel in ["", "all", "0", "g:0", "1", "g:1", "61", "g:61"] {
        let ev = svc
            .load_catalog(
                "series",
                Some(sentinel),
                None,
                None,
                0,
                20,
                AbrCap::P1080,
                LocaleCode::Ru,
                t0 + 10,
            )
            .expect("series sentinel");
        match ev {
            CoreEvent::CatalogSlice { items, .. } => {
                assert_eq!(
                    items.len(),
                    base_count,
                    "series with filter={sentinel:?} must return all {base_count} items, not 0"
                );
            }
            other => panic!("expected CatalogSlice, got {other:?}"),
        }
    }
    assert_eq!(
        svc.client().call_count(),
        calls_after_warm,
        "all-series sentinel filters must share the warm cache key with 0 extra HTTP calls"
    );
}

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;
use tvos_app_sweettv::{
    SweetStore, base_show_title, compute_can_archive, normalize_id, normalize_timestamp,
    strip_programme_prefix,
};
use tvos_protocol::LocaleCode;
use tvos_store::StoreError;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tvos_app_sweettv_{prefix}_{}_{seq}",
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

#[test]
fn sweet_store_acl_normalization_secrets_and_signout_wipe() {
    assert_eq!(
        strip_programme_prefix("Прем'єра. Х/ф «Матриця»", LocaleCode::Uk),
        "Матриця"
    );
    assert_eq!(
        strip_programme_prefix("Прем’єра: Х/с «Кріпосна»", LocaleCode::Uk),
        "Кріпосна"
    );
    assert_eq!(
        strip_programme_prefix("Т/с \"Кріпосна\"", LocaleCode::Uk),
        "Кріпосна"
    );
    assert_eq!(
        strip_programme_prefix("Д/ф: Космос", LocaleCode::Uk),
        "Космос"
    );
    assert_eq!(
        strip_programme_prefix("М/ф Шрек", LocaleCode::Uk),
        "Шрек"
    );
    assert_eq!(
        strip_programme_prefix("Анонс! Новий випуск", LocaleCode::Uk),
        "Новий випуск"
    );
    assert_eq!(
        strip_programme_prefix("Премьера. Х/ф «Матрица»", LocaleCode::Ru),
        "Матрица"
    );
    assert_eq!(
        strip_programme_prefix("Д/с — Тайны космоса", LocaleCode::Ru),
        "Тайны космоса"
    );
    assert_eq!(
        strip_programme_prefix("Premiere: Feature Film: Inception", LocaleCode::En),
        "Inception"
    );
    assert_eq!(
        strip_programme_prefix("TV Series - Silo", LocaleCode::En),
        "Silo"
    );
    assert_eq!(
        strip_programme_prefix("Documentary · Planet Earth", LocaleCode::En),
        "Planet Earth"
    );
    assert_eq!(
        strip_programme_prefix("New: Special Report", LocaleCode::En),
        "Special Report"
    );
    assert_eq!(
        strip_programme_prefix("New: Pilot", LocaleCode::En),
        "Pilot"
    );
    assert_eq!(
        strip_programme_prefix("Premiere: Show", LocaleCode::En),
        "Show"
    );
    assert_eq!(
        strip_programme_prefix("Premiere - Title", LocaleCode::En),
        "Title"
    );
    // Ordinary English & full-word titles without explicit punctuation separator must remain intact
    assert_eq!(
        strip_programme_prefix("New York Stories", LocaleCode::En),
        "New York Stories"
    );
    assert_eq!(
        strip_programme_prefix("New Girl", LocaleCode::En),
        "New Girl"
    );
    assert_eq!(
        strip_programme_prefix("Documentary Now", LocaleCode::En),
        "Documentary Now"
    );
    assert_eq!(
        strip_programme_prefix("Новинка сезону", LocaleCode::Uk),
        "Новинка сезону"
    );
    assert_eq!(
        strip_programme_prefix("Новинка: Сенсація", LocaleCode::Uk),
        "Сенсація"
    );
    // Ambiguous English word "New" must not be stripped in Uk/Ru locales
    assert_eq!(
        strip_programme_prefix("New York Stories", LocaleCode::Ru),
        "New York Stories"
    );
    assert_eq!(
        base_show_title("Т/с «Слід». Сезон 2. Серія 5", LocaleCode::Uk),
        "Слід"
    );

    assert_eq!(normalize_id(&json!("900719925474099")), "900719925474099");
    assert_eq!(normalize_timestamp(&json!(1_700_000_000_000i64)), 1_700_000_000);
    assert_eq!(normalize_timestamp(&json!("1700000000")), 1_700_000_000);

    let now_s = 1_700_100_000i64;
    assert!(compute_can_archive(true, 7, true, now_s - 3600, now_s));
    assert!(!compute_can_archive(true, 7, true, now_s - 8 * 86_400, now_s));
    assert!(!compute_can_archive(false, 7, true, now_s - 3600, now_s));
    assert!(!compute_can_archive(true, 7, false, now_s - 3600, now_s));
    assert!(!compute_can_archive(true, 7, true, now_s + 600, now_s));

    let tmp = TempDir::new("sweet_db");
    let sweet = SweetStore::open(tmp.path.join("sweettv.db")).expect("open SweetStore");
    assert_eq!(sweet.journal_mode().unwrap().to_lowercase(), "wal");

    let channels_doc = json!({
        "status": "OK",
        "categories": [
            { "id": 1000, "caption": "Всі", "order": 0 },
            { "id": 1, "caption": "Фільми", "order": 1 }
        ],
        "list": [
            {
                "id": 101,
                "name": "СТБ HD",
                "number": 1,
                "slug": "stb-hd",
                "icon_v2_url": "https://static.sweet.tv/cdn-cgi/image/width=200/stb.png",
                "catchup": true,
                "catchup_duration": 7,
                "available": true,
                "category": [1000, 1],
                "epg": [
                    {
                        "id": "5001",
                        "text": "Х/ф «Тіні забутих предків»",
                        "time_start": (now_s - 7200) * 1000,
                        "time_stop": (now_s - 3600) * 1000,
                        "available": true,
                        "tv_show_id": 77,
                        "season_number": 1,
                        "episode_number": 2
                    }
                ]
            }
        ]
    });

    let count = sweet
        .upsert_channels(&channels_doc, now_s)
        .expect("upsert channels");
    assert_eq!(count, 1);

    let summaries = sweet.get_channel_summaries().expect("get channel summaries");
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].archive_hours, 168);

    let hits = sweet.search_channels("стб", true).expect("search channels");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["cid"], "101");

    assert!(matches!(
        sweet.upsert_title_detail(
            &json!({
                "id": "movie:1",
                "title": "Test",
                "watch_info": { "url": "https://cdn.example/stream.m3u8" }
            }),
            now_s
        ),
        Err(StoreError::SecretRefused(_))
    ));
    assert!(matches!(
        sweet.put_swr(
            "link:1",
            &json!({ "link_type": "HLS", "url": "https://cdn.example/master.m3u8" }),
            60.0,
            now_s as f64
        ),
        Err(StoreError::SecretRefused(_))
    ));
    assert!(matches!(
        sweet.upsert_channels(
            &json!({ "status": "OK", "authorization": "Bearer secret123", "list": [] }),
            now_s
        ),
        Err(StoreError::SecretRefused(_))
    ));

    sweet
        .upsert_title_detail(
            &json!({
                "id": "movie:1",
                "title": "Матриця",
                "year": 1999,
                "duration": 8160,
                "seasons": []
            }),
            now_s,
        )
        .expect("upsert valid title");
    sweet
        .upsert_collection("col:1", "Топ", "Movie", &json!(["movie:1"]), now_s)
        .expect("upsert collection");
    sweet
        .put_swr("movies:main", &json!({ "items": [1, 2, 3] }), 300.0, now_s as f64)
        .expect("put swr");

    let swr_hit = sweet
        .get_swr("movies:main", 3600.0, (now_s + 10) as f64)
        .expect("get swr")
        .expect("swr hit");
    assert!(!swr_hit.stale);
    assert_eq!(swr_hit.data["items"], json!([1, 2, 3]));

    sweet.clear().expect("atomic clear");
    let counts = sweet.table_row_counts().expect("row counts");
    assert_eq!(counts["channels"], 0);
    assert_eq!(counts["channel_categories"], 0);
    assert_eq!(counts["programmes"], 0);
    assert_eq!(counts["titles"], 0);
    assert_eq!(counts["episodes"], 0);
    assert_eq!(counts["collections"], 0);
    assert_eq!(counts["search_index"], 0);
    assert_eq!(counts["swr_cache"], 0);
}

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use image::{ImageFormat, RgbaImage};
use serde_json::json;
use tvos_protocol::{
    ChannelSummary, EpgProgram, ImageProvider, MediaRef, MediaRefKind, NavStackEntry,
    QuickResumeCapsule, SourceApp,
};
use tvos_store::{
    CatalogSnapshot, DEFAULT_RAM_BUDGET_BYTES, MAX_RAM_BUDGET_BYTES, MAX_SNAPSHOT_BYTES,
    MAX_THUMBNAIL_BYTES, MIN_RAM_BUDGET_BYTES, QuickResumeStore, RamStore, RamStoreConfig,
    StateStore, StoreError, decode_webp_to_rgba, encode_rgba_to_webp, libwebp_version,
    normalize_image_uri, webp_info,
};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tvos_store_test_{prefix}_{}_{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn make_gradient_rgba(width: u32, height: u32, seed: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let r = ((x * 7 + u32::from(seed) * 19) % 255) as u8;
            let g = ((y * 11 + u32::from(seed) * 31) % 255) as u8;
            let b = (((x ^ y) * 5 + u32::from(seed) * 13) % 255) as u8;
            out.extend_from_slice(&[r, g, b, 255]);
        }
    }
    out
}

fn encode_test_image(width: u32, height: u32, seed: u8, fmt: ImageFormat) -> Vec<u8> {
    let rgba = make_gradient_rgba(width, height, seed);
    let img = RgbaImage::from_raw(width, height, rgba).expect("valid rgba buffer");
    let mut cursor = Cursor::new(Vec::new());
    if fmt == ImageFormat::Jpeg {
        image::DynamicImage::ImageRgba8(img)
            .into_rgb8()
            .write_to(&mut cursor, fmt)
            .expect("encode jpeg");
    } else {
        img.write_to(&mut cursor, fmt).expect("encode png");
    }
    cursor.into_inner()
}

#[test]
fn libwebp_encode_decode_round_trip() {
    assert!(libwebp_version() > 0);
    let rgba = make_gradient_rgba(64, 48, 7);
    let webp = encode_rgba_to_webp(&rgba, 64, 48, 90.0).expect("encode webp");
    assert!(webp_info(&webp) == Some((64, 48)));

    let (w, h, decoded) = decode_webp_to_rgba(&webp).expect("decode webp");
    assert_eq!((w, h), (64, 48));
    assert_eq!(decoded.len(), 64 * 48 * 4);
    // Lossy WebP preserves opaque alpha and stays close to original RGB values.
    assert_eq!(decoded[3], 255);
    assert!(decoded[0].abs_diff(rgba[0]) <= 12);
}

#[test]
fn ram_store_config_and_cloudflare_uri_normalization() {
    let tmp = TempDir::new("cfg");
    assert!(RamStoreConfig::new(&tmp.path, MIN_RAM_BUDGET_BYTES - 1).is_err());
    assert!(RamStoreConfig::new(&tmp.path, MAX_RAM_BUDGET_BYTES + 1).is_err());
    let cfg = RamStoreConfig::new(&tmp.path, DEFAULT_RAM_BUDGET_BYTES).expect("valid 45 MB cap");
    assert_eq!(cfg.total_budget_bytes, 45 * 1024 * 1024);

    assert_eq!(
        normalize_image_uri(
            "https://static.sweet.tv/cdn-cgi/image/width=400,format=auto/https://img.sweet.tv/poster/42.png"
        ),
        "https://img.sweet.tv/poster/42.png"
    );
    assert_eq!(
        normalize_image_uri(
            "https://static.sweet.tv/cdn-cgi/image/w=300,q=80/images/ch_101.png"
        ),
        "https://static.sweet.tv/images/ch_101.png"
    );
    assert_eq!(
        normalize_image_uri("/cdn-cgi/image/width=200/assets/logo.jpg"),
        "/assets/logo.jpg"
    );
}

#[test]
fn ram_store_png_jpeg_ingest_and_image_provider_decode() {
    let tmp = TempDir::new("img_ingest");
    let store = RamStore::new(
        RamStoreConfig::new(&tmp.path, DEFAULT_RAM_BUDGET_BYTES).expect("valid config"),
    )
    .expect("create RamStore");

    let png_bytes = encode_test_image(48, 32, 3, ImageFormat::Png);
    let jpeg_bytes = encode_test_image(64, 36, 9, ImageFormat::Jpeg);

    let norm_png = store
        .put_image(
            "https://cdn.sweet.tv/cdn-cgi/image/width=300/posters/p1.png",
            &png_bytes,
        )
        .expect("ingest png");
    assert_eq!(norm_png, "https://cdn.sweet.tv/posters/p1.png");

    store
        .put_image("cache://poster/p2.webp", &jpeg_bytes)
        .expect("ingest jpeg");

    let provider: &dyn ImageProvider = &store;
    let (w1, h1, rgba1) = provider
        .get_rgba("https://cdn.sweet.tv/posters/p1.png")
        .expect("decode png-derived webp");
    assert_eq!((w1, h1), (48, 32));
    assert_eq!(rgba1.len(), 48 * 32 * 4);

    // Also resolve cache:// alias with or without .webp suffix.
    let (w2, h2, rgba2) = provider
        .get_rgba("cache://poster/p2")
        .expect("decode jpeg-derived webp");
    assert_eq!((w2, h2), (64, 36));
    assert_eq!(rgba2.len(), 64 * 36 * 4);
}

#[test]
fn ram_store_strict_cap_and_circular_lru_eviction() {
    let tmp = TempDir::new("lru");
    // Use tight deterministic budget: 12 KB total, 6 KB poster cache cap.
    let store = RamStore::new(
        RamStoreConfig::for_testing(&tmp.path, 12 * 1024, 6 * 1024).expect("test config"),
    )
    .expect("create RamStore");

    // Generate distinct ~1.5-2.5 KB WebP posters.
    let mut keys = Vec::new();
    for i in 0..8u8 {
        let key = format!("cache://poster/item_{i}");
        let rgba = make_gradient_rgba(96, 96, i.wrapping_mul(17));
        store
            .put_image_rgba(&key, 96, 96, &rgba)
            .expect("insert poster");
        // Touch item_0 right after item_1 so item_0 is promoted over item_1 if still resident.
        if i == 1 {
            let _ = store.get_webp("cache://poster/item_0");
        }
        keys.push(key);
        let stats = store.stats();
        assert!(
            stats.poster_bytes <= 6 * 1024,
            "poster_bytes {} exceeded 6 KB cap",
            stats.poster_bytes
        );
        assert!(
            stats.total_bytes <= 12 * 1024,
            "total_bytes {} exceeded 12 KB cap",
            stats.total_bytes
        );
    }

    let stats = store.stats();
    assert!(stats.evicted_posters > 0);
    // Newest poster must remain resident; oldest must have been evicted.
    assert!(store.has_poster("cache://poster/item_7"));
    assert!(!store.has_poster("cache://poster/item_0"));

    // Now push non-active EPG slices past total cap while protecting active channel.
    store.set_active_channel(Some("ch_active"));
    let active_prog = vec![EpgProgram {
        id: "e_active".to_owned(),
        channel_id: "ch_active".to_owned(),
        title: "Active Show".to_owned(),
        subtitle: Some("Protected".to_owned()),
        start_ms: 1_000,
        end_ms: 2_000,
        poster_uri: None,
        can_archive: Some(true),
    }];
    store
        .put_epg_slice("ch_active", active_prog)
        .expect("insert active EPG");

    for c in 0..30 {
        let cid = format!("ch_{c}");
        let progs = (0..12)
            .map(|p| EpgProgram {
                id: format!("p_{c}_{p}"),
                channel_id: cid.clone(),
                title: format!("Programme {c}-{p} with longer title for RAM usage"),
                subtitle: None,
                start_ms: p * 1000,
                end_ms: (p + 1) * 1000,
                poster_uri: None,
                can_archive: Some(true),
            })
            .collect();
        store.put_epg_slice(&cid, progs).expect("insert EPG slice");
        assert!(store.ram_bytes_used() <= 12 * 1024);
    }

    let after = store.stats();
    assert!(after.total_bytes <= 12 * 1024);
    assert!(after.evicted_epg_slices > 0);
    // Active channel slice survived eviction; oldest non-active slice did not.
    assert!(store.get_epg_slice("ch_active").is_some());
    assert!(store.get_epg_slice("ch_0").is_none());
}

#[test]
fn catalog_zst_round_trip_300_channels_under_50ms() {
    let tmp = TempDir::new("catalog_zst");
    let store = RamStore::new(
        RamStoreConfig::new(&tmp.path, DEFAULT_RAM_BUDGET_BYTES).expect("45 MB budget"),
    )
    .expect("create RamStore");

    let mut channels = Vec::with_capacity(300);
    let mut epg_slices = BTreeMap::new();
    let mut logos = BTreeMap::new();

    // Pre-encode one small realistic logo WebP and vary bytes slightly per channel.
    let base_logo_rgba = make_gradient_rgba(40, 24, 5);
    let base_logo_webp = encode_rgba_to_webp(&base_logo_rgba, 40, 24, 80.0).expect("encode logo");

    for i in 1..=300u32 {
        let cid = format!("ch_{i}");
        let logo_uri = format!("cache://logo/{cid}.webp");
        channels.push(ChannelSummary {
            id: cid.clone(),
            number: i,
            title: format!("Channel {i} HD"),
            logo_uri: logo_uri.clone(),
            archive_hours: 168,
            categories: Some(vec!["all".to_owned(), "hd".to_owned()]),
            favourite: Some(i % 10 == 0),
        });

        // 7 days * 8 programs/day = 56 programmes per channel => 16,800 EPG items total.
        let mut progs = Vec::with_capacity(56);
        let base_ts = 1_700_000_000_000i64;
        for d in 0..7i64 {
            for slot in 0..8i64 {
                let start = base_ts + (d * 8 + slot) * 3_600_000;
                progs.push(EpgProgram {
                    id: format!("e_{i}_{d}_{slot}"),
                    channel_id: cid.clone(),
                    title: format!("Show {d}-{slot}"),
                    subtitle: None,
                    start_ms: start,
                    end_ms: start + 3_600_000,
                    poster_uri: None,
                    can_archive: Some(true),
                });
            }
        }
        epg_slices.insert(cid, progs);
        logos.insert(logo_uri, base_logo_webp.clone());
    }

    let snap = CatalogSnapshot {
        version: 1,
        created_at_ms: 1_700_000_000_000,
        channels: channels.clone(),
        epg_slices: epg_slices.clone(),
        logos: logos.clone(),
    };
    store.apply_snapshot(&snap).expect("apply 300-ch snapshot");
    assert!(store.ram_bytes_used() <= DEFAULT_RAM_BUDGET_BYTES);

    let snap_path = store.catalog_snapshot_path();
    let compressed_len = store
        .save_catalog_snapshot(Some(&snap_path), 1_700_000_000_000)
        .expect("save catalog.zst");
    assert!(compressed_len > 0);
    assert!(snap_path.exists());

    let cold_store = RamStore::new(
        RamStoreConfig::new(&tmp.path, DEFAULT_RAM_BUDGET_BYTES).expect("45 MB budget"),
    )
    .expect("create cold RamStore");

    let start = Instant::now();
    let loaded = cold_store
        .load_catalog_snapshot(Some(&snap_path))
        .expect("load catalog.zst");
    let elapsed = start.elapsed();

    assert!(
        elapsed.as_millis() < 50,
        "cold load took {} ms (budget < 50 ms)",
        elapsed.as_millis()
    );
    assert_eq!(loaded.channels.len(), 300);
    assert_eq!(loaded.epg_slices.len(), 300);
    assert_eq!(loaded.logos.len(), 300);
    assert_eq!(loaded, snap);
    assert_eq!(cold_store.channels().len(), 300);
}

#[test]
fn state_store_wal_persistence_and_secret_refused() {
    let tmp = TempDir::new("state_db");
    let db_path = tmp.path.join("state.db");

    {
        let store = StateStore::open(&db_path).expect("open StateStore");
        assert_eq!(store.journal_mode().unwrap().to_lowercase(), "wal");

        store
            .upsert_resume(
                "sw:movie:123",
                "sweettv",
                45_000,
                5_400_000,
                false,
                1_700_000_100.0,
                Some(&json!({ "title": "Matrix", "requires_auth": true })),
            )
            .expect("upsert resume");
        store
            .set_favourite(
                "ch_101",
                "sweettv",
                "СТБ HD",
                "cache://logo/ch_101.webp",
                None,
                1_700_000_200.0,
            )
            .expect("set favourite");
        store
            .record_app_launch("sweettv", 1_700_000_300.0)
            .expect("record app launch");
        store.set_pref("lang", "uk").expect("set pref");
        store
            .set_pref("available_without_auth", "true")
            .expect("exempt auth flag pref");

        // SecretRefused checks on every write surface.
        assert!(matches!(
            store.upsert_resume(
                "yt:1",
                "youtube",
                10,
                100,
                false,
                1.0,
                Some(&json!({ "token": "ya29.abc123456" }))
            ),
            Err(StoreError::SecretRefused(_))
        ));
        assert!(matches!(
            store.set_favourite(
                "fav1",
                "youtube",
                "Bad",
                "https://x.test?access_token=AIzaSyDummyGoogleApiKey12345",
                None,
                1.0
            ),
            Err(StoreError::SecretRefused(_))
        ));
        assert!(matches!(
            store.set_pref("apiKey", "AIzaSyDummyGoogleApiKey12345"),
            Err(StoreError::SecretRefused(_))
        ));
        assert!(matches!(
            store.set_pref("note", "GOCSPX-abcDEF123456_secret"),
            Err(StoreError::SecretRefused(_))
        ));
    }

    // Reopen and verify WAL persistence.
    let reopened = StateStore::open(&db_path).expect("reopen StateStore");
    let res = reopened
        .get_resume("sw:movie:123")
        .expect("query resume")
        .expect("resume present");
    assert_eq!(res.pos_ms, 45_000);
    assert_eq!(res.meta["title"], "Matrix");
    assert!(reopened.is_favourite("ch_101").unwrap());
    assert_eq!(reopened.get_pref("lang").unwrap().as_deref(), Some("uk"));
    assert_eq!(reopened.get_app_recent().unwrap()[0].0, "sweettv");
}

#[test]
fn quick_resume_store_bounds_latency_and_secrets() {
    let tmp = TempDir::new("quick_resume");
    let qr = QuickResumeStore::open(tmp.path.join("state.db")).expect("open QuickResumeStore");

    let thumb_rgba = make_gradient_rgba(160, 90, 11);
    let thumb_webp = encode_rgba_to_webp(&thumb_rgba, 160, 90, 75.0).expect("encode webp thumb");
    assert!(thumb_webp.len() <= MAX_THUMBNAIL_BYTES);

    let capsule = QuickResumeCapsule {
        app_id: SourceApp::Sweettv,
        section: "channels".to_owned(),
        filter: "hd".to_owned(),
        focus_key: "ch_101".to_owned(),
        scroll_index: 4,
        nav_stack: vec![NavStackEntry {
            key: "channels".to_owned(),
            title: "Канали".to_owned(),
        }],
        media_ref: Some(MediaRef {
            kind: MediaRefKind::Archive,
            id: "epg_555".to_owned(),
            position_ms: 120_000,
        }),
        snapshot_uri: Some("cache://thumb/qr_sweettv.webp".to_owned()),
        updated_at_ms: 1_700_000_500_000,
    };

    let t_save = Instant::now();
    let stored_bytes = qr
        .save("default", &capsule, Some(&thumb_webp))
        .expect("save capsule");
    let save_ms = t_save.elapsed().as_millis();
    assert!(stored_bytes <= MAX_SNAPSHOT_BYTES);
    assert!(save_ms < 5, "save took {save_ms} ms (budget < 5 ms)");

    let t_restore = Instant::now();
    let restored = qr
        .restore(SourceApp::Sweettv, "default")
        .expect("restore query")
        .expect("capsule exists");
    let restore_ms = t_restore.elapsed().as_millis();
    assert!(restore_ms < 5, "restore took {restore_ms} ms (budget < 5 ms)");
    assert_eq!(restored.capsule, capsule);
    assert_eq!(restored.thumbnail_webp.as_deref(), Some(thumb_webp.as_slice()));

    // Verify disk durability across flush + reopen.
    qr.flush().expect("flush WAL writes");
    drop(qr);
    let reopened_qr = QuickResumeStore::open(tmp.path.join("state.db")).expect("reopen QuickResumeStore");
    let persisted = reopened_qr
        .restore(SourceApp::Sweettv, "default")
        .expect("restore reopened")
        .expect("persisted capsule exists");
    assert_eq!(persisted.capsule, capsule);
    assert_eq!(persisted.thumbnail_webp.as_deref(), Some(thumb_webp.as_slice()));

    // Reject oversized thumbnail (> 24 KB).
    let huge_thumb = vec![0u8; MAX_THUMBNAIL_BYTES + 1];
    assert!(matches!(
        reopened_qr.save("default", &capsule, Some(&huge_thumb)),
        Err(StoreError::ThumbnailTooLarge { .. })
    ));

    // Reject oversized snapshot (> 64 KB).
    let mut huge_capsule = capsule.clone();
    huge_capsule.focus_key = "x".repeat(MAX_SNAPSHOT_BYTES + 100);
    assert!(matches!(
        reopened_qr.save("default", &huge_capsule, None),
        Err(StoreError::SnapshotTooLarge { .. })
    ));

    // Reject secrets in capsule.
    let mut secret_capsule = capsule;
    secret_capsule.filter = "Bearer eyJhbGciOiJIUzI1NiJ9.payload12345.sig".to_owned();
    assert!(matches!(
        reopened_qr.save("default", &secret_capsule, None),
        Err(StoreError::SecretRefused(_))
    ));
}

#[test]
fn ram_store_apply_snapshot_rolls_back_when_active_epg_exceeds_budget() {
    let tmp = TempDir::new("snap_rollback");
    let budget = 8 * 1024;
    let store = RamStore::new(
        RamStoreConfig::for_testing(&tmp.path, budget, 4 * 1024).expect("test config"),
    )
    .expect("create RamStore");

    let initial_ch = ChannelSummary {
        id: "ch_init".to_owned(),
        number: 1,
        title: "Initial Channel".to_owned(),
        logo_uri: "cache://logo/ch_init.webp".to_owned(),
        archive_hours: 24,
        categories: None,
        favourite: None,
    };
    store
        .set_channels(vec![initial_ch.clone()])
        .expect("set initial channel");
    let poster_rgba = make_gradient_rgba(48, 48, 1);
    store
        .put_image_rgba("cache://poster/keep_me", 48, 48, &poster_rgba)
        .expect("insert poster");
    store.set_active_channel(Some("ch_active"));

    let bytes_before = store.ram_bytes_used();
    assert!(bytes_before <= budget);

    // Build a snapshot whose channels+logos fit, but whose active EPG slice pushes total over budget.
    let mut oversized_progs = Vec::new();
    for i in 0..80 {
        oversized_progs.push(EpgProgram {
            id: format!("ep_{i}"),
            channel_id: "ch_active".to_owned(),
            title: format!("Long Programme Title Number {i} With Padding Text"),
            subtitle: Some("Detailed subtitle text to increase byte footprint".to_owned()),
            start_ms: i * 1000,
            end_ms: (i + 1) * 1000,
            poster_uri: None,
            can_archive: Some(true),
        });
    }
    let mut epg_slices = BTreeMap::new();
    epg_slices.insert("ch_active".to_owned(), oversized_progs);
    let oversized_snap = CatalogSnapshot {
        version: 1,
        created_at_ms: 1_700_000_000_000,
        channels: vec![ChannelSummary {
            id: "ch_active".to_owned(),
            number: 2,
            title: "Active".to_owned(),
            logo_uri: "cache://logo/ch_active.webp".to_owned(),
            archive_hours: 24,
            categories: None,
            favourite: None,
        }],
        epg_slices,
        logos: BTreeMap::new(),
    };

    let err = store
        .apply_snapshot(&oversized_snap)
        .expect_err("oversized active EPG slice must be rejected");
    assert!(matches!(err, StoreError::BudgetExceeded { .. }));
    assert!(store.ram_bytes_used() <= budget);
    assert_eq!(store.ram_bytes_used(), bytes_before);
    assert_eq!(store.channels(), vec![initial_ch]);
    assert!(store.has_poster("cache://poster/keep_me"));
}

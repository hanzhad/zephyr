use std::collections::BTreeMap;
use std::sync::Arc;

use tvos_app_sweettv::{
    MockSweetClient, NextUpMode, SweetLinkProtocol, SweetStore, SweetTvService, resolve_next_up,
    strip_cloudflare_image_proxy, sweettv_channel_tabs,
};
use tvos_protocol::{AbrCap, CoreEvent, LocaleCode, ResumePosition};

#[test]
fn sweettv_9_tabs_sd_twin_dedup_4k_gate_episodes_next_up_and_uncached_getlink() {
    // 1. 9-tab taxonomy
    let tabs_ru = sweettv_channel_tabs(LocaleCode::Ru);
    assert_eq!(tabs_ru.len(), 9);
    assert_eq!(tabs_ru[0].id, "main");
    assert_eq!(tabs_ru[7].id, "fast");
    assert_eq!(tabs_ru[8].id, "all");
    assert_eq!(sweettv_channel_tabs(LocaleCode::Uk).len(), 9);
    assert_eq!(sweettv_channel_tabs(LocaleCode::En).len(), 9);

    let store = Arc::new(SweetStore::open_in_memory().unwrap());
    let svc = SweetTvService::new(MockSweetClient::with_default_fixtures(), Arc::clone(&store));

    // 2. SD-twin dedup + 4K gate at 1080p vs Unlimited
    let channels_1080 = svc
        .load_channels(AbrCap::P1080, "all", "", LocaleCode::Uk, 1_700_000_100)
        .unwrap();
    let titles_1080: Vec<&str> = channels_1080.iter().map(|c| c.title.as_str()).collect();
    assert!(!titles_1080.contains(&"1+1"), "SD twin should be hidden");
    assert!(titles_1080.contains(&"1+1 HD"));
    assert!(
        !titles_1080.contains(&"Eurosport 4K UHD"),
        "4K channel must be gated at 1080p"
    );
    assert!(titles_1080.contains(&"Comedy 24/7"));

    // Fast 24/7 tab filter
    let fast_only = svc
        .load_channels(AbrCap::P1080, "fast", "", LocaleCode::En, 1_700_000_100)
        .unwrap();
    assert_eq!(fast_only.len(), 1);
    assert_eq!(fast_only[0].title, "Comedy 24/7");

    // Unlimited unlocks 4K UHD
    let channels_uhd = svc
        .load_channels(AbrCap::Unlimited, "all", "", LocaleCode::En, 1_700_000_100)
        .unwrap();
    assert!(channels_uhd.iter().any(|c| c.title == "Eurosport 4K UHD"));
    assert!(channels_uhd[0].logo_uri.starts_with("https://cdn.sweet.tv/images/"));

    // 3. /cdn-cgi/image/ HQ artwork recovery
    assert_eq!(
        strip_cloudflare_image_proxy(
            "https://cdn.sweet.tv/cdn-cgi/image/width=1280,format=auto/images/vod/501_b.jpg"
        ),
        "https://cdn.sweet.tv/images/vod/501_b.jpg"
    );

    // 4. GetConfiguration title/name mapping
    let cfg = svc.get_configuration(LocaleCode::Uk).unwrap();
    assert!(cfg.genres.iter().any(|g| g.id == "10" && g.label == "Фантастика"));
    assert!(cfg.genres.iter().any(|g| g.id == "11" && g.label == "Драма"));
    assert!(!cfg.genres.iter().any(|g| g.id == "12"));
    assert_eq!(cfg.countries.get(&1).map(String::as_str), Some("США"));
    assert_eq!(cfg.countries.get(&2).map(String::as_str), Some("Україна"));

    // 5. Movies 4K UHD gate
    let movies_1080 = svc
        .load_catalog("movies", None, None, None, 0, 20, AbrCap::P1080, LocaleCode::Uk, 1_700_000_100)
        .unwrap();
    if let CoreEvent::CatalogSlice { items, .. } = movies_1080 {
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Dune: Part Two");
        assert_eq!(
            items[0].banner_uri.as_deref(),
            Some("https://cdn.sweet.tv/images/vod/501_b.jpg")
        );
    } else {
        panic!("expected CatalogSlice");
    }

    let movies_uhd = svc
        .load_catalog("movies", None, None, None, 0, 20, AbrCap::Unlimited, LocaleCode::Uk, 1_700_000_100)
        .unwrap();
    if let CoreEvent::CatalogSlice { items, .. } = movies_uhd {
        assert_eq!(items.len(), 2);
    } else {
        panic!("expected CatalogSlice");
    }

    // 6. duration > 0 released episode gate (ignoring playable_episode_ids) + unreleased collapse
    let silo = svc
        .load_vod_detail("503", LocaleCode::Uk, 1_700_000_100)
        .unwrap();
    let eps = &silo.seasons.as_ref().unwrap()[0].episodes;
    // Fixture had 2 released (1001, 1002) and 2 duration==0 stubs (1003, 1004)
    // playable_episode_ids had [1001, 1003] which must be ignored!
    assert_eq!(eps.len(), 3);
    assert_eq!(eps[0].id, "1001");
    assert!(eps[0].coming_soon.is_none());
    assert_eq!(eps[1].id, "1002");
    assert!(eps[1].coming_soon.is_none());
    assert_eq!(eps[2].id, "1003");
    assert_eq!(eps[2].coming_soon, Some(true));

    // 7. Next Up resolver
    let mut resume = BTreeMap::new();
    let start_up = resolve_next_up(&silo, &resume).unwrap();
    assert_eq!(start_up.mode, NextUpMode::Start);
    assert_eq!(start_up.episode.id, "1001");

    // Mark ep 1001 watched -> Next Up picks ep 1002
    resume.insert(
        "vod:503:1001".to_owned(),
        ResumePosition {
            position_ms: 2_990_000,
            duration_ms: 3_000_000,
            updated_at_ms: 100,
        },
    );
    let next_up = resolve_next_up(&silo, &resume).unwrap();
    assert_eq!(next_up.mode, NextUpMode::Next);
    assert_eq!(next_up.episode.id, "1002");

    // Partial watch on ep 1002 -> Resume
    resume.insert(
        "vod:503:1002".to_owned(),
        ResumePosition {
            position_ms: 600_000,
            duration_ms: 2_940_000,
            updated_at_ms: 200,
        },
    );
    let resume_up = resolve_next_up(&silo, &resume).unwrap();
    assert_eq!(resume_up.mode, NextUpMode::Resume);
    assert_eq!(resume_up.episode.id, "1002");
    assert_eq!(resume_up.resume_position_ms, 600_000);

    // 8. Uncached GetLink (top-level url + link_type before http_stream) & zero persistence
    let link = svc
        .resolve_vod_link(503, Some(1002), 88, AbrCap::P1080, LocaleCode::Uk)
        .unwrap();
    assert_eq!(link.protocol, SweetLinkProtocol::Hls);
    assert_eq!(link.url, "https://edge.sweet.tv/vod/503/master.m3u8?sig=transient");

    // Verify SweetStore did NOT persist watch_info or GetLink URL
    let stored = store.get_title_detail("vod:503").unwrap().unwrap();
    let stored_str = stored.to_string();
    assert!(!stored_str.contains("watch_info"));
    assert!(!stored_str.contains("master.m3u8"));
    assert!(!stored_str.contains("sig=transient"));

    // 9. Filter & query applied independently in load_catalog
    let by_genre_10 = svc
        .load_catalog(
            "movies",
            Some("g:10"),
            None,
            None,
            0,
            20,
            AbrCap::Unlimited,
            LocaleCode::Uk,
            1_700_000_100,
        )
        .unwrap();
    if let CoreEvent::CatalogSlice { items, .. } = by_genre_10 {
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "501");
    } else {
        panic!("expected CatalogSlice");
    }

    let by_genre_11 = svc
        .load_catalog(
            "movies",
            Some("g:11"),
            None,
            None,
            0,
            20,
            AbrCap::Unlimited,
            LocaleCode::Uk,
            1_700_000_100,
        )
        .unwrap();
    if let CoreEvent::CatalogSlice { items, .. } = by_genre_11 {
        assert!(items.is_empty());
    } else {
        panic!("expected CatalogSlice");
    }

    let by_query_only = svc
        .load_catalog(
            "movies",
            None,
            None,
            Some("Planet"),
            0,
            20,
            AbrCap::Unlimited,
            LocaleCode::Uk,
            1_700_000_100,
        )
        .unwrap();
    if let CoreEvent::CatalogSlice { items, .. } = by_query_only {
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "502");
    } else {
        panic!("expected CatalogSlice");
    }
}

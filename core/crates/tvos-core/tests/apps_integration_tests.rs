use std::collections::BTreeMap;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use serde_json::json;
use tvos_arbiter::DisplayStateMachine;
use tvos_cast::{CastManagerConfig, CastReceiverManager};
use tvos_protocol::{
    AbrCap, CastOwner, CoreEvent, ItemState, LocaleCode, OnboardingActionKind, OnboardingDoc,
    OnboardingFlow, OnboardingState, ResumePosition, SearchKind, SourceApp, VodKind, YtHasChannel,
    YtKeyChecks,
};
use tvos_app_miracast::MiracastService;
use tvos_app_onboarding::{
    KEY_WIZARD_TTL_MS, OnboardingActionInput, OnboardingService, SWEETTV_SIGNIN_TTL_MS,
    ServiceError, YOUTUBE_SIGNIN_TTL_MS, is_google_api_key_valid, is_google_client_id_valid,
    is_google_client_secret_valid, onboarding_file_path, read_onboarding_doc,
    validate_youtube_key_inputs, write_onboarding_doc_atomic,
};
use tvos_app_sweettv::{
    MockSweetClient, NextUpMode, SweetLinkProtocol, SweetStore, SweetTvService, resolve_next_up,
    strip_cloudflare_image_proxy, sweettv_channel_tabs,
};
use tvos_app_youtube::{
    MockYouTubeClient, YouTubeAccountContext, YouTubeApiClient, YouTubeApiRequest,
    YouTubeClientError, YouTubeSection, YouTubeService, YouTubeStateCard,
    build_youtube_search_request, clean_youtube_text,
};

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

#[test]
fn youtube_7_sections_4_search_kinds_folder_drilldown_pagination_and_state_cards() {
    let client = MockYouTubeClient::from_default_fixture();
    let svc = YouTubeService::new(client);
    let signed_in = YouTubeAccountContext::default();

    // 1. All 7 sections work
    for sec in YouTubeSection::ALL {
        let query = if sec == YouTubeSection::Search {
            Some("rust")
        } else {
            None
        };
        let resp = svc
            .load_catalog(
                sec.as_str(),
                None,
                Some(SearchKind::Video),
                None,
                query,
                0,
                16,
                LocaleCode::En,
                &signed_in,
            )
            .unwrap();
        assert_eq!(resp.state_card, YouTubeStateCard::None, "section {:?}", sec);
        if let CoreEvent::CatalogSlice { items, .. } = resp.event {
            assert!(!items.is_empty(), "section {:?} should have items", sec);
        } else {
            panic!("expected CatalogSlice");
        }
    }

    // 2. 4 search kinds (Video, Channel, Playlist, Live) + build_youtube_search_request
    let expected_kinds = [
        (SearchKind::Video, VodKind::YoutubeVideo, None),
        (SearchKind::Channel, VodKind::YoutubeChannel, None),
        (SearchKind::Playlist, VodKind::YoutubePlaylist, None),
        (SearchKind::Live, VodKind::YoutubeVideo, Some(true)),
    ];
    for (kind, expected_vod_kind, expected_live) in expected_kinds {
        let req = build_youtube_search_request("rust", kind, None, None);
        let direct = svc.client().execute(&req, &signed_in).unwrap();
        assert_eq!(direct.items[0].kind, expected_vod_kind);
        assert_eq!(direct.items[0].is_live, expected_live);

        let resp = svc
            .load_catalog(
                "search",
                None,
                Some(kind),
                None,
                Some("rust"),
                0,
                16,
                LocaleCode::En,
                &signed_in,
            )
            .unwrap();
        assert_eq!(resp.state_card, YouTubeStateCard::None);
        if let CoreEvent::CatalogSlice { items, .. } = resp.event {
            assert_eq!(items[0].kind, expected_vod_kind);
            assert_eq!(items[0].is_live, expected_live);
        } else {
            panic!("expected CatalogSlice");
        }
    }

    // 3. Auto-pagination across page_token=PAGE2
    let paged = svc
        .load_catalog(
            "recommendations",
            None,
            None,
            None,
            None,
            0,
            10,
            LocaleCode::En,
            &signed_in,
        )
        .unwrap();
    if let CoreEvent::CatalogSlice { items, total, .. } = paged.event {
        assert_eq!(items.len(), 3, "should auto-paginate page 1 + page 2");
        assert_eq!(total, 3);
        assert_eq!(items[0].title, "Rust Embedded Deep Dive");
        assert_eq!(items[1].channel_title.as_deref(), Some("Kernel Craft"));
        assert_eq!(items[2].id, "3JZ_D3ELwOQ");
    } else {
        panic!("expected CatalogSlice");
    }

    // 4. Folder drill-down via direct playlist ID
    let folder = svc
        .load_catalog(
            "playlists",
            Some("PL_TEST_123"),
            None,
            None,
            None,
            0,
            10,
            LocaleCode::En,
            &signed_in,
        )
        .unwrap();
    if let CoreEvent::CatalogSlice { folder_id, items, .. } = folder.event {
        assert_eq!(folder_id.as_deref(), Some("PL_TEST_123"));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "M7lc1UVf-VE");
    } else {
        panic!("expected CatalogSlice");
    }

    // Direct Browse, PlaylistItems, VideoDetails + clean_youtube_text
    let browse_resp = svc
        .client()
        .execute(
            &YouTubeApiRequest::Browse {
                browse_id: "FEtrending".to_owned(),
                params: None,
                page_token: None,
            },
            &signed_in,
        )
        .unwrap();
    assert_eq!(browse_resp.items[0].id, "fJ9rUzIMcZQ");

    let playlist_resp = svc
        .client()
        .execute(
            &YouTubeApiRequest::PlaylistItems {
                playlist_id: "PL_TEST_123".to_owned(),
                page_token: None,
            },
            &signed_in,
        )
        .unwrap();
    assert_eq!(playlist_resp.items[0].id, "M7lc1UVf-VE");

    let details = svc
        .load_video_details(&["dQw4w9WgXcQ".to_owned()], &signed_in)
        .unwrap();
    assert_eq!(details.len(), 1);
    assert_eq!(
        details[0].description.as_deref(),
        Some("Deep dive into embedded Rust systems.")
    );
    assert_eq!(clean_youtube_text("<b>Hello</b>\u{200B}  World"), "Hello World");

    // 5. State card transitions: NeedKey -> SignIn -> NoChannel -> Error -> Empty
    let no_key = YouTubeAccountContext {
        keys_configured: false,
        signed_in: false,
        has_channel: YtHasChannel::Unknown,
    };
    let r_need_key = svc
        .load_catalog("subscriptions", None, None, None, None, 0, 10, LocaleCode::En, &no_key)
        .unwrap();
    assert_eq!(r_need_key.state_card, YouTubeStateCard::NeedKey);

    let need_signin = YouTubeAccountContext {
        keys_configured: true,
        signed_in: false,
        has_channel: YtHasChannel::Unknown,
    };
    let r_signin = svc
        .load_catalog("subscriptions", None, None, None, None, 0, 10, LocaleCode::En, &need_signin)
        .unwrap();
    assert_eq!(r_signin.state_card, YouTubeStateCard::SignIn);

    let no_channel = YouTubeAccountContext {
        keys_configured: true,
        signed_in: true,
        has_channel: YtHasChannel::No,
    };
    let empty_client = MockYouTubeClient::new();
    empty_client.insert_error(
        "browse:FEsubscriptions",
        YouTubeClientError::Api {
            code: 403,
            message: "Channel not found".to_owned(),
        },
    );
    empty_client.insert_error(
        "browse:FEtrending",
        YouTubeClientError::Network("timeout".to_owned()),
    );
    let err_svc = YouTubeService::new(empty_client);
    let r_no_ch = err_svc
        .load_catalog("subscriptions", None, None, None, None, 0, 10, LocaleCode::En, &no_channel)
        .unwrap();
    assert_eq!(r_no_ch.state_card, YouTubeStateCard::NoChannel);

    let r_err = err_svc
        .load_catalog("trending", None, None, None, None, 0, 10, LocaleCode::En, &signed_in)
        .unwrap();
    assert_eq!(r_err.state_card, YouTubeStateCard::Error);

    let r_empty = err_svc
        .load_catalog("history", None, None, None, None, 0, 10, LocaleCode::En, &signed_in)
        .unwrap();
    assert_eq!(r_empty.state_card, YouTubeStateCard::Empty);
}

#[test]
fn onboarding_ttls_0_based_step_key_wizard_atomic_io_and_secret_refused() {
    let tmp = std::env::temp_dir().join(format!(
        "tvos_onboarding_test_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);

    let svc = OnboardingService::new(Some(tmp.clone()));
    let now_ms = 1_700_000_000_000i64;

    // 1. YouTube sign-in (10 min TTL, 0-based step)
    let yt_ev = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Youtube,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::Start,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms,
        )
        .unwrap();
    let CoreEvent::OnboardingState { docs } = yt_ev else {
        panic!("expected OnboardingState");
    };
    assert_eq!(docs.len(), 1);
    let yt_doc = &docs[0];
    assert_eq!(yt_doc.step, 0);
    assert_eq!(yt_doc.steps.len(), 3);
    assert_eq!(yt_doc.expires_ms, now_ms + YOUTUBE_SIGNIN_TTL_MS);
    assert!(yt_doc
        .link
        .as_deref()
        .unwrap()
        .starts_with("https://www.youtube.com/activate?user_code="));

    // Read atomically from disk
    let on_disk = read_onboarding_doc(&tmp, SourceApp::Youtube, now_ms + 1000)
        .unwrap()
        .expect("youtube.json readable");
    assert_eq!(on_disk.step, 0);
    // Expired after 10 min
    assert!(
        read_onboarding_doc(&tmp, SourceApp::Youtube, now_ms + YOUTUBE_SIGNIN_TTL_MS)
            .unwrap()
            .is_none()
    );

    // 2. SWEET.TV partner sign-in (6 hr TTL)
    let sw_ev = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::Start,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms,
        )
        .unwrap();
    let CoreEvent::OnboardingState { docs: sw_docs } = sw_ev else {
        panic!("expected OnboardingState");
    };
    let sw_doc = sw_docs
        .iter()
        .find(|d| d.service == SourceApp::Sweettv)
        .unwrap();
    assert_eq!(sw_doc.step, 0);
    assert_eq!(sw_doc.expires_ms, now_ms + SWEETTV_SIGNIN_TTL_MS);
    assert!(sw_doc
        .link
        .as_deref()
        .unwrap()
        .starts_with("https://sweet.tv/addDevice?connectCode="));

    // Renew code
    let renew_ev = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::Renew,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms + 5000,
        )
        .unwrap();
    let CoreEvent::OnboardingState { docs: ren_docs } = renew_ev else {
        panic!("expected OnboardingState");
    };
    let ren_sw = ren_docs
        .iter()
        .find(|d| d.service == SourceApp::Sweettv)
        .unwrap();
    assert_ne!(ren_sw.code, sw_doc.code);
    assert_eq!(ren_sw.expires_ms, now_ms + 5000 + SWEETTV_SIGNIN_TTL_MS);

    // StepNext advances 0 -> 1 -> 2 -> Done
    let _ = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::StepNext,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms + 6000,
        )
        .unwrap();
    let s2 = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::StepNext,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms + 7000,
        )
        .unwrap();
    if let CoreEvent::OnboardingState { docs } = s2 {
        let d = docs.iter().find(|d| d.service == SourceApp::Sweettv).unwrap();
        assert_eq!(d.step, 2);
        assert_eq!(d.state, OnboardingState::Active);
    }
    let done = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::StepNext,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms + 8000,
        )
        .unwrap();
    if let CoreEvent::OnboardingState { docs } = done {
        let d = docs.iter().find(|d| d.service == SourceApp::Sweettv).unwrap();
        assert_eq!(d.state, OnboardingState::Done);
        assert_eq!(d.step, 2);
    }

    // 3. YouTube 4-step Key Wizard + local format validators + boolean keys_validated
    assert!(is_google_api_key_valid(concat!("AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namR12345")));
    assert!(!is_google_api_key_valid("short"));
    assert!(is_google_client_id_valid(
        "1234567890-abcdef123.apps.googleusercontent.com"
    ));
    assert!(!is_google_client_id_valid("bad.example.com"));
    assert!(is_google_client_secret_valid("GOCSPX-abcdef123456"));
    assert!(!is_google_client_secret_valid("not-a-secret"));

    let checks = validate_youtube_key_inputs(
        concat!("AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namR12345"),
        "1234567890-abcdef123.apps.googleusercontent.com",
        "GOCSPX-abcdef123456",
    )
    .unwrap();
    assert_eq!(
        checks,
        YtKeyChecks {
            key: true,
            client_id: true,
            secret: true
        }
    );

    let kw_start = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Youtube,
                flow: OnboardingFlow::Keys,
                action: OnboardingActionKind::Start,
                step: None,
                tick_id: None,
                checks: None,
            },
            now_ms,
        )
        .unwrap();
    if let CoreEvent::OnboardingState { docs } = kw_start {
        let d = docs.iter().find(|d| d.service == SourceApp::Youtube).unwrap();
        assert_eq!(d.steps.len(), 4);
        assert_eq!(d.step, 0);
        assert_eq!(d.expires_ms, now_ms + KEY_WIZARD_TTL_MS);
    }

    let kw_tick = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Youtube,
                flow: OnboardingFlow::Keys,
                action: OnboardingActionKind::TickToggle,
                step: None,
                tick_id: Some("key".to_owned()),
                checks: None,
            },
            now_ms + 1000,
        )
        .unwrap();
    if let CoreEvent::OnboardingState { docs } = kw_tick {
        let d = docs.iter().find(|d| d.service == SourceApp::Youtube).unwrap();
        let items = d.items.as_ref().unwrap();
        assert_eq!(items[0].s, ItemState::Ok);
        assert_eq!(items[1].s, ItemState::Wait);
    }

    let kw_done = svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Youtube,
                flow: OnboardingFlow::Keys,
                action: OnboardingActionKind::KeysValidated,
                step: None,
                tick_id: None,
                checks: Some(checks),
            },
            now_ms + 2000,
        )
        .unwrap();
    if let CoreEvent::OnboardingState { docs } = kw_done {
        let d = docs.iter().find(|d| d.service == SourceApp::Youtube).unwrap();
        assert_eq!(d.state, OnboardingState::Done);
        assert_eq!(d.step, 3);
    }
    assert!(svc.yt_keys_configured());

    // 4. SecretRefused when raw AIza or GOCSPX strings are injected into OnboardingDoc
    let mut bad_doc: OnboardingDoc = on_disk.clone();
    bad_doc.title.tv = concat!("Key is AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namR12345").to_owned();
    let err1 = svc.publish_doc(bad_doc.clone()).unwrap_err();
    assert!(matches!(err1, ServiceError::SecretRefused(_)));

    let mut bad_doc2 = on_disk.clone();
    bad_doc2.code = Some("GOCSPX-abcdef123456".to_owned());
    let err2 = write_onboarding_doc_atomic(&tmp, &bad_doc2).unwrap_err();
    assert!(matches!(err2, ServiceError::SecretRefused(_)));

    // Also verify read_onboarding_doc refuses poisoned file on disk
    let poisoned_path = onboarding_file_path(&tmp, SourceApp::Youtube);
    let mut raw_val = serde_json::to_value(&on_disk).unwrap();
    raw_val["hint"]["tv"] = json!("leaked GOCSPX-abcdef123456");
    std::fs::write(&poisoned_path, serde_json::to_string(&raw_val).unwrap()).unwrap();
    let read_err = read_onboarding_doc(&tmp, SourceApp::Youtube, now_ms + 500).unwrap_err();
    assert!(matches!(read_err, ServiceError::SecretRefused(_)));

    // 5. OnboardingService::new reloads unexpired docs on startup and discards expired/secret-bearing docs
    let reload_dir = std::env::temp_dir().join(format!(
        "tvos_onboarding_reload_test_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&reload_dir);
    let real_now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    let writer_svc = OnboardingService::new(Some(reload_dir.clone()));
    writer_svc
        .handle_action(
            OnboardingActionInput {
                service: SourceApp::Sweettv,
                flow: OnboardingFlow::Signin,
                action: OnboardingActionKind::Start,
                step: None,
                tick_id: None,
                checks: None,
            },
            real_now_ms,
        )
        .unwrap();
    // Write a secret-bearing youtube.json directly on disk
    let mut leaked_yt = on_disk.clone();
    leaked_yt.service = SourceApp::Youtube;
    leaked_yt.expires_ms = real_now_ms + YOUTUBE_SIGNIN_TTL_MS;
    let mut leaked_val = serde_json::to_value(&leaked_yt).unwrap();
    leaked_val["title"]["tv"] = json!(concat!("AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namR12345"));
    std::fs::write(
        onboarding_file_path(&reload_dir, SourceApp::Youtube),
        serde_json::to_string(&leaked_val).unwrap(),
    )
    .unwrap();

    let reloaded = OnboardingService::new(Some(reload_dir.clone()));
    let active = reloaded.active_docs(real_now_ms);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].service, SourceApp::Sweettv);

    // Expired sweettv.json is discarded on startup
    let mut expired_sw = active[0].clone();
    expired_sw.expires_ms = real_now_ms - 1_000;
    write_onboarding_doc_atomic(&reload_dir, &expired_sw).unwrap();
    let reloaded_expired = OnboardingService::new(Some(reload_dir.clone()));
    assert!(reloaded_expired.active_docs(real_now_ms).is_empty());

    let _ = std::fs::remove_dir_all(&reload_dir);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn miracast_service_m1_m7_connect_emits_cast_state_and_teardown_returns_shell() {
    let arbiter = Arc::new(DisplayStateMachine::new());
    let cast_mgr = Arc::new(CastReceiverManager::new(CastManagerConfig::default()));
    let svc = MiracastService::with_cast_bridge(
        Arc::clone(&arbiter) as Arc<dyn tvos_app_miracast::DisplayArbitrator>,
        Arc::clone(&cast_mgr) as Arc<dyn tvos_app_miracast::CastBridge>,
        19000,
    );

    let event_count = Arc::new(AtomicUsize::new(0));
    let event_count_cb = Arc::clone(&event_count);
    svc.set_event_callback(Arc::new(move |ev| {
        if matches!(ev, CoreEvent::CastState { .. }) {
            event_count_cb.fetch_add(1, Ordering::SeqCst);
        }
    }));

    assert_eq!(svc.current_cast_state().owner, CastOwner::Shell);
    assert!(svc.is_p2p_allowed(false, false));

    // Drive two consecutive Miracast RTSP M1 -> M7 -> teardown cycles
    for cycle in 0..2 {
        svc.feed_rtsp(b"OPTIONS * RTSP/1.0\r\nCSeq: 1\r\nRequire: org.wfa.wfd1.0\r\n\r\n")
            .unwrap();
        let m3_body = "wfd_video_formats\r\nwfd_client_rtp_ports\r\nmicrosoft_max_bitrate\r\n";
        let m3_req = format!(
            "GET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 2\r\nContent-Length: {}\r\n\r\n{}",
            m3_body.len(),
            m3_body
        );
        svc.feed_rtsp(m3_req.as_bytes()).unwrap();

        let m4_m5 = concat!(
            "wfd_presentation_URL: rtsp://192.168.1.50/wfd1.0/streamid=0 none\r\n",
            "wfd_video_formats: 00 00 01 10 00000100 00000000 00000000 00 0000 0000 00 none none\r\n",
            "wfd_trigger_method: SETUP\r\n"
        );
        let m4_req = format!(
            "SET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 3\r\nContent-Length: {}\r\n\r\n{}",
            m4_m5.len(),
            m4_m5
        );
        svc.feed_rtsp(m4_req.as_bytes()).unwrap();
        svc.feed_rtsp(b"RTSP/1.0 200 OK\r\nCSeq: 2\r\nSession: 7F3A9C21;timeout=30\r\n\r\n")
            .unwrap();

        let m7 = svc.feed_rtsp(b"RTSP/1.0 200 OK\r\nCSeq: 3\r\n\r\n").unwrap();
        assert!(m7.is_playing, "cycle {cycle} must reach playing");
        assert_eq!(m7.events.len(), 1);
        match &m7.events[0] {
            CoreEvent::CastState { cast } => assert_eq!(cast.owner, CastOwner::Miracast),
            other => panic!("expected CastState, got {other:?}"),
        }
        assert_eq!(svc.current_cast_state().owner, CastOwner::Miracast);
        assert!(!svc.is_p2p_allowed(false, false));

        // Teardown returns to Shell and emits CAST_STATE { owner: "shell" }
        let td_events = svc.teardown().unwrap();
        assert_eq!(td_events.len(), 1);
        match &td_events[0] {
            CoreEvent::CastState { cast } => assert_eq!(cast.owner, CastOwner::Shell),
            other => panic!("expected CastState, got {other:?}"),
        }
        assert_eq!(svc.current_cast_state().owner, CastOwner::Shell);
        assert!(!svc.is_playing());
        assert!(svc.is_p2p_allowed(false, false));
    }
    assert_eq!(event_count.load(Ordering::SeqCst), 4);
}

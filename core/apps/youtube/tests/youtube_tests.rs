use tvos_app_youtube::{
    MockYouTubeClient, YouTubeAccountContext, YouTubeApiClient, YouTubeApiRequest,
    YouTubeClientError, YouTubeSection, YouTubeService, YouTubeStateCard,
    build_youtube_search_request, clean_youtube_text,
};
use tvos_protocol::{CoreEvent, LocaleCode, SearchKind, VodKind, YtHasChannel};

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
    if let CoreEvent::CatalogSlice {
        folder_id, items, ..
    } = folder.event
    {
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
        .load_catalog(
            "subscriptions",
            None,
            None,
            None,
            None,
            0,
            10,
            LocaleCode::En,
            &no_key,
        )
        .unwrap();
    assert_eq!(r_need_key.state_card, YouTubeStateCard::NeedKey);

    let need_signin = YouTubeAccountContext {
        keys_configured: true,
        signed_in: false,
        has_channel: YtHasChannel::Unknown,
    };
    let r_signin = svc
        .load_catalog(
            "subscriptions",
            None,
            None,
            None,
            None,
            0,
            10,
            LocaleCode::En,
            &need_signin,
        )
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
        .load_catalog(
            "subscriptions",
            None,
            None,
            None,
            None,
            0,
            10,
            LocaleCode::En,
            &no_channel,
        )
        .unwrap();
    assert_eq!(r_no_ch.state_card, YouTubeStateCard::NoChannel);

    let r_err = err_svc
        .load_catalog(
            "trending",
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
    assert_eq!(r_err.state_card, YouTubeStateCard::Error);

    let r_empty = err_svc
        .load_catalog(
            "history",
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
    assert_eq!(r_empty.state_card, YouTubeStateCard::Empty);
}

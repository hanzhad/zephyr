use std::sync::Arc;

use serde_json::json;
use tvos_app_sweettv::{
    MockSweetClient, SweetLinkProtocol, SweetStore, SweetTvService,
};
use tvos_app_sweettv::live_client::sweettv_stream_headers;
use tvos_player::playback_core::StreamResolver;
use tvos_player::{DvrPlayerController, PlayerController, StreamProtocol};
use tvos_protocol::{AbrCap, ClientCommand, ContentSource, LocaleCode, PlaybackMode};

fn open_stream_live_fixture() -> serde_json::Value {
    json!({
        "result": "OK",
        "http_stream": {
            "host": { "address": "edge1.sweet.tv" },
            "url": "/live/101/index.m3u8?token=transient-live"
        },
        "mirrors": [
            {
                "host": { "address": "edge2.sweet.tv" },
                "url": "/live/101/index.m3u8?token=transient-live"
            },
            {
                "host": { "address": "edge3.sweet.tv" },
                "url": "/live/101/index.m3u8?token=transient-live"
            }
        ],
        "scheme": "HTTP_HLS",
        "drm_type": "DRM_NONE"
    })
}

fn open_stream_archive_dash_fixture() -> serde_json::Value {
    json!({
        "result": "OK",
        "http_stream": {
            "host": { "address": "arch1.sweet.tv" },
            "url": "/archive/101/9001/manifest.mpd?sig=transient-arch"
        },
        "mirrors": [
            {
                "host": { "address": "arch2.sweet.tv" },
                "url": "/archive/101/9001/manifest.mpd?sig=transient-arch"
            }
        ],
        "scheme": "HTTP_DASH",
        "drm_type": "DRM_WIDEVINE",
        "license_server": "https://drm.sweet.tv/widevine/license"
    })
}

fn vod_get_link_fixture() -> serde_json::Value {
    json!({
        "status": "OK",
        "url": "https://vod-edge1.sweet.tv/vod/503/master.m3u8?sig=transient-vod",
        "link_type": "HLS",
        "http_stream": {
            "host": { "address": "vod-fallback.sweet.tv" },
            "url": "/vod/503/fallback.mpd"
        },
        "scheme": "HTTP_DASH",
        "license_url": "https://drm.sweet.tv/vod/license"
    })
}

#[test]
fn open_tv_stream_calls_openstream_json_for_live_and_archive_with_host_failover() {
    let store = Arc::new(SweetStore::open_in_memory().expect("open sweet store"));
    let mock = MockSweetClient::new();
    mock.insert_reply("TvService/OpenStream.json", open_stream_live_fixture());

    let svc = SweetTvService::new(mock, store.clone());

    // Live stream request omits epg_id and picks first non-excluded host
    let live = svc
        .open_tv_stream(101, None, &[], LocaleCode::Uk)
        .expect("open live stream");
    assert_eq!(live.host, "edge1.sweet.tv");
    assert_eq!(
        live.stream_url,
        "https://edge1.sweet.tv/live/101/index.m3u8?token=transient-live"
    );
    assert_eq!(live.protocol, StreamProtocol::Hls);
    assert_eq!(live.candidates.len(), 3);
    assert!(!live.drm_widevine);

    // Excluding edge1 rotates to edge2
    let rotated = svc
        .open_tv_stream(101, None, &["edge1.sweet.tv"], LocaleCode::Uk)
        .expect("open live stream rotated");
    assert_eq!(rotated.host, "edge2.sweet.tv");
    assert_eq!(
        rotated.stream_url,
        "https://edge2.sweet.tv/live/101/index.m3u8?token=transient-live"
    );

    // Archive request includes epg_id and parses Widevine DASH
    svc.client()
        .insert_reply("TvService/OpenStream.json", open_stream_archive_dash_fixture());
    let arch = svc
        .open_tv_stream(101, Some(9001), &[], LocaleCode::Uk)
        .expect("open archive stream");
    assert_eq!(arch.host, "arch1.sweet.tv");
    assert_eq!(arch.protocol, StreamProtocol::Mpd);
    assert!(arch.drm_widevine);
    assert_eq!(
        arch.license_url.as_deref(),
        Some("https://drm.sweet.tv/widevine/license")
    );

    // Verify request payloads sent to SweetHttpClient
    let calls = svc.client().recorded_calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].0, "TvService/OpenStream.json");
    assert_eq!(calls[0].1["channel_id"], json!(101));
    assert!(calls[0].1.get("epg_id").is_none());
    assert_eq!(calls[2].1["channel_id"], json!(101));
    assert_eq!(calls[2].1["epg_id"], json!(9001));

    // Stream URLs must never be persisted in SweetStore
    assert_eq!(store.swr_cache_stats().expect("swr stats").0, 0);
}

#[test]
fn resolve_vod_link_and_resolve_vod_stream_parse_top_level_url_before_http_stream() {
    let store = Arc::new(SweetStore::open_in_memory().expect("open sweet store"));
    let mock = MockSweetClient::new();
    mock.insert_reply("MovieService/GetLink.json", vod_get_link_fixture());

    let svc = SweetTvService::new(mock, store.clone());

    let link = svc
        .resolve_vod_link(503, Some(1002), 88, AbrCap::P1080, LocaleCode::En)
        .expect("resolve_vod_link");
    assert_eq!(
        link.url,
        "https://vod-edge1.sweet.tv/vod/503/master.m3u8?sig=transient-vod"
    );
    assert_eq!(link.protocol, SweetLinkProtocol::Hls);
    assert_eq!(
        link.license_url.as_deref(),
        Some("https://drm.sweet.tv/vod/license")
    );

    // resolve_vod_stream supports host exclusion failover to http_stream fallback
    let fallback = svc
        .resolve_vod_stream(
            503,
            Some(1002),
            88,
            AbrCap::P1080,
            &["vod-edge1.sweet.tv"],
            LocaleCode::En,
        )
        .expect("resolve_vod_stream fallback");
    assert_eq!(fallback.host, "vod-fallback.sweet.tv");
    assert_eq!(
        fallback.stream_url,
        "https://vod-fallback.sweet.tv/vod/503/fallback.mpd"
    );
    assert_eq!(fallback.candidates.len(), 2);

    assert_eq!(store.swr_cache_stats().expect("swr stats").0, 0);
}

#[test]
fn sweettv_service_implements_stream_resolver_for_dvr_player_controller() {
    let store = Arc::new(SweetStore::open_in_memory().expect("open sweet store"));
    let mock = MockSweetClient::new();
    mock.insert_reply("TvService/OpenStream.json", open_stream_live_fixture());
    mock.insert_reply("MovieService/GetLink.json", vod_get_link_fixture());

    let svc = Arc::new(SweetTvService::new(mock, store));
    let resolver: Arc<dyn StreamResolver> = svc.clone();

    let base_ms: i64 = 1_700_000_000_000;
    let ctrl = DvrPlayerController::new_headless(base_ms).expect("create controller");
    ctrl.set_stream_resolver(resolver);
    ctrl.set_stream_headers(sweettv_stream_headers());

    // PlayChannel resolves live stream via OpenStream.json and calls load_url
    let live_snap = ctrl
        .execute_command(
            &ClientCommand::PlayChannel {
                tx_id: 1,
                channel_id: "101".to_owned(),
                start_timestamp_ms: None,
            },
            base_ms,
        )
        .expect("play live channel");
    assert_eq!(live_snap.mode, PlaybackMode::Live);
    assert!(ctrl.is_media_loaded());
    assert_eq!(
        ctrl.active_stream().expect("live active stream").stream_url,
        "https://edge1.sweet.tv/live/101/index.m3u8?token=transient-live"
    );

    // PlayContent resolves VOD stream via GetLink.json and calls load_url
    let vod_snap = ctrl
        .execute_command(
            &ClientCommand::PlayContent {
                tx_id: 2,
                source: ContentSource::Vod,
                content_id: "vod:503".to_owned(),
                episode_id: Some("1002".to_owned()),
                start_offset_ms: Some(15_000),
            },
            base_ms + 1_000,
        )
        .expect("play vod");
    assert_eq!(vod_snap.mode, PlaybackMode::Vod);
    assert_eq!(
        ctrl.active_stream().expect("vod active stream").stream_url,
        "https://vod-edge1.sweet.tv/vod/503/master.m3u8?sig=transient-vod"
    );

    // Verify stream headers include Origin and Referer for SWEET.TV CDN
    let hdrs = sweettv_stream_headers();
    assert!(hdrs.iter().any(|(k, v)| k.eq_ignore_ascii_case("origin") && v == "https://sweet.tv"));
    assert!(hdrs.iter().any(|(k, v)| k.eq_ignore_ascii_case("referer") && v == "https://sweet.tv/"));
}

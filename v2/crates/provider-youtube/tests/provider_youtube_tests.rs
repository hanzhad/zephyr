//! Offline contract tests for `provider-youtube` (`YouTubeProvider`).
//!
//! All tests run strictly offline via DI (`HostScopedHttp<FakeHttpTransport>`).
//! Zero live network calls, zero `#[ignore]`, zero raw tokens.

use contracts::provider::{DrmScheme, MediaKind, MediaProvider, ProviderError, ProviderId};
use http_port::fake::FakeHttpTransport;
use http_port::{HostPolicy, HostScopedHttp, HttpError, HttpMethod, HttpResponse};
use provider_youtube::YouTubeProvider;

const YT_SEARCH_RESPONSE_JSON: &str = r#"{
  "contents": {
    "twoColumnSearchResultsRenderer": {
      "primaryContents": {
        "sectionListRenderer": {
          "contents": [
            {
              "itemSectionRenderer": {
                "contents": [
                  {
                    "videoRenderer": {
                      "videoId": "vid_vod_720",
                      "title": { "runs": [{ "text": "Rust Embedded Showcase" }] },
                      "lengthText": { "simpleText": "12:34" },
                      "ownerText": { "runs": [{ "text": "Zephyr Labs" }] },
                      "thumbnail": {
                        "thumbnails": [
                          { "url": "https://i.ytimg.com/vi/vid_vod_720/hqdefault.jpg" }
                        ]
                      }
                    }
                  },
                  {
                    "videoRenderer": {
                      "videoId": "vid_live_hls",
                      "title": { "runs": [{ "text": "Zephyr Live News" }] },
                      "badges": [
                        { "metadataBadgeRenderer": { "style": "BADGE_STYLE_TYPE_LIVE_NOW", "label": "LIVE" } }
                      ],
                      "ownerText": { "runs": [{ "text": "Zephyr News" }] },
                      "thumbnail": {
                        "thumbnails": [
                          { "url": "https://i.ytimg.com/vi/vid_live_hls/hqdefault.jpg" }
                        ]
                      }
                    }
                  }
                ]
              }
            }
          ]
        }
      }
    }
  }
}"#;

const YT_EMPTY_SEARCH_JSON: &str = r#"{
  "contents": {
    "twoColumnSearchResultsRenderer": {
      "primaryContents": {
        "sectionListRenderer": {
          "contents": []
        }
      }
    }
  }
}"#;

const YT_VOD_PLAYER_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "OK"
  },
  "videoDetails": {
    "videoId": "vid_vod_720",
    "title": "Rust Embedded Showcase",
    "lengthSeconds": "754",
    "isLiveContent": false
  },
  "streamingData": {
    "expiresInSeconds": "21600",
    "formats": [
      {
        "itag": 18,
        "url": "https://rr1.googlevideo.example/videoplayback?id=vod360",
        "mimeType": "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
        "width": 640,
        "height": 360,
        "bitrate": 500000
      },
      {
        "itag": 22,
        "url": "https://rr1.googlevideo.example/videoplayback?id=vod720",
        "mimeType": "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"",
        "width": 1280,
        "height": 720,
        "bitrate": 2000000
      }
    ]
  }
}"#;

const EXPECTED_HLS_MANIFEST_URL: &str =
    "https://manifest.googlevideo.example/api/manifest/hls_variant/live/playlist.m3u8";

const YT_LIVE_HLS_PLAYER_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "OK"
  },
  "videoDetails": {
    "videoId": "vid_live_hls",
    "title": "Zephyr Live News",
    "isLiveContent": true
  },
  "streamingData": {
    "hlsManifestUrl": "https://manifest.googlevideo.example/api/manifest/hls_variant/live/playlist.m3u8"
  }
}"#;

const YT_UNPLAYABLE_PLAYER_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "UNPLAYABLE",
    "reason": "Video unavailable"
  }
}"#;

const YT_ERROR_PLAYER_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "ERROR",
    "reason": "This video has been removed"
  }
}"#;

const YT_LOGIN_REQUIRED_PLAYER_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "LOGIN_REQUIRED",
    "reason": "Sign in to confirm you're not a bot"
  }
}"#;

const YT_NO_STREAMING_DATA_PLAYER_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "OK"
  },
  "videoDetails": {
    "videoId": "vid_missing_stream",
    "title": "Missing Streams",
    "isLiveContent": false
  }
}"#;

fn make_provider(fake: FakeHttpTransport) -> YouTubeProvider<HostScopedHttp<FakeHttpTransport>> {
    let policy = HostPolicy::from_allowed_hosts([
        "www.youtube.com",
        "www.googleapis.com",
        "i.ytimg.com",
    ]);
    YouTubeProvider::new(HostScopedHttp::new(fake, policy))
}

#[test]
fn capabilities_and_provider_id_match_youtube_contract() {
    let provider = make_provider(FakeHttpTransport::new());

    assert_eq!(provider.provider_id(), &ProviderId("youtube".to_string()));

    let caps = provider.capabilities();
    assert!(caps.supports_live, "YouTube provider must support live HLS");
    assert!(caps.supports_vod, "YouTube provider must support VOD");
    assert!(!caps.supports_epg, "YouTube provider must not advertise EPG");
    assert!(
        caps.supported_drm.contains(&DrmScheme::None),
        "YouTube provider must support clear non-DRM playback"
    );
    assert!(
        !caps.allowed_asset_hosts.is_empty(),
        "YouTube provider must declare allowed asset hosts"
    );
}

#[test]
fn fetch_catalog_maps_search_vod_and_live_items() {
    let fake = FakeHttpTransport::new();
    fake.stub_matching(
        HttpMethod::Post,
        "/youtubei/v1/search",
        Ok(HttpResponse::new(200, YT_SEARCH_RESPONSE_JSON)),
    );
    fake.stub_matching(
        HttpMethod::Post,
        "/youtubei/v1/browse",
        Ok(HttpResponse::new(200, YT_SEARCH_RESPONSE_JSON)),
    );
    let provider = make_provider(fake.clone());

    let items = provider
        .fetch_catalog("rust")
        .expect("fetch_catalog should succeed for stubbed search JSON");
    assert_eq!(items.len(), 2, "expected VOD and live items from fixture");

    let vod = items
        .iter()
        .find(|item| item.id == "vid_vod_720")
        .expect("VOD item must be mapped");
    assert_eq!(vod.provider, ProviderId("youtube".to_string()));
    assert_eq!(vod.kind, MediaKind::Movie);
    assert_eq!(vod.title, "Rust Embedded Showcase");
    assert_eq!(vod.drm_scheme, DrmScheme::None);

    let live = items
        .iter()
        .find(|item| item.id == "vid_live_hls")
        .expect("live item must be mapped");
    assert_eq!(live.provider, ProviderId("youtube".to_string()));
    assert_eq!(live.kind, MediaKind::LiveChannel);
    assert_eq!(live.title, "Zephyr Live News");
    assert_eq!(live.drm_scheme, DrmScheme::None);

    assert!(
        fake.request_count() >= 1,
        "fetch_catalog must issue an HTTP request through injected transport"
    );
    assert!(
        fake.recorded()
            .iter()
            .all(|req| req.url.starts_with("https://www.youtube.com/")),
        "catalog requests must target www.youtube.com"
    );
}

#[test]
fn fetch_catalog_returns_empty_vec_when_no_videos_match() {
    let fake = FakeHttpTransport::new();
    fake.stub_matching(
        HttpMethod::Post,
        "/youtubei/v1/search",
        Ok(HttpResponse::new(200, YT_EMPTY_SEARCH_JSON)),
    );
    fake.stub_matching(
        HttpMethod::Post,
        "/youtubei/v1/browse",
        Ok(HttpResponse::new(200, YT_EMPTY_SEARCH_JSON)),
    );
    let provider = make_provider(fake);

    let items = provider
        .fetch_catalog("no-results-query")
        .expect("empty search response must succeed with empty vec");
    assert!(items.is_empty());
}

#[test]
fn resolve_stream_selects_vod_progressive_h264_within_720p() {
    let fake = FakeHttpTransport::new();
    fake.stub_matching(
        HttpMethod::Post,
        "/youtubei/v1/player",
        Ok(HttpResponse::new(200, YT_VOD_PLAYER_JSON)),
    );
    let provider = make_provider(fake);

    let stream = provider
        .resolve_stream("vid_vod_720")
        .expect("VOD player response must resolve stream");
    assert_eq!(stream.media_id, "vid_vod_720");
    assert!(!stream.is_live);
    assert_eq!(stream.drm_scheme, DrmScheme::None);
    assert_eq!(
        stream.uri,
        "https://rr1.googlevideo.example/videoplayback?id=vod720"
    );
}

#[test]
fn resolve_stream_returns_hls_manifest_url_for_livestream() {
    let fake = FakeHttpTransport::new();
    fake.stub_matching(
        HttpMethod::Post,
        "/youtubei/v1/player",
        Ok(HttpResponse::new(200, YT_LIVE_HLS_PLAYER_JSON)),
    );
    let provider = make_provider(fake);

    let stream = provider
        .resolve_stream("vid_live_hls")
        .expect("livestream hlsManifestUrl must resolve");
    assert_eq!(stream.media_id, "vid_live_hls");
    assert!(stream.is_live, "hlsManifestUrl stream must be marked live");
    assert_eq!(stream.drm_scheme, DrmScheme::None);
    assert_eq!(stream.uri, EXPECTED_HLS_MANIFEST_URL);
}

#[test]
fn resolve_stream_maps_unplayable_and_missing_streams_to_not_found() {
    for body in [
        YT_UNPLAYABLE_PLAYER_JSON,
        YT_ERROR_PLAYER_JSON,
        YT_NO_STREAMING_DATA_PLAYER_JSON,
    ] {
        let fake = FakeHttpTransport::new();
        fake.push_response(Ok(HttpResponse::new(200, body)));
        let provider = make_provider(fake);

        let err = provider
            .resolve_stream("vid_bad")
            .expect_err("unplayable or missing stream must fail cleanly");
        assert!(
            matches!(err, ProviderError::NotFound { .. }),
            "expected NotFound for {body}, got {err:?}"
        );
    }
}

#[test]
fn resolve_stream_maps_login_required_to_auth_required() {
    let fake = FakeHttpTransport::new();
    fake.push_response(Ok(HttpResponse::new(200, YT_LOGIN_REQUIRED_PLAYER_JSON)));
    let provider = make_provider(fake);

    let err = provider
        .resolve_stream("vid_auth")
        .expect_err("LOGIN_REQUIRED must return AuthRequired");
    assert!(
        matches!(err, ProviderError::AuthRequired { ref provider } if provider.0 == "youtube"),
        "expected AuthRequired(youtube), got {err:?}"
    );
}

#[test]
fn resolve_stream_rejects_invalid_media_id_without_http_call() {
    let fake = FakeHttpTransport::new();
    let provider = make_provider(fake.clone());

    for invalid_id in ["", "   ", "../secret", "bad id/with spaces"] {
        let err = provider
            .resolve_stream(invalid_id)
            .expect_err("invalid media ID must be rejected");
        assert!(
            matches!(err, ProviderError::NotFound { .. }),
            "expected NotFound for invalid id {invalid_id:?}, got {err:?}"
        );
    }
    assert_eq!(
        fake.request_count(),
        0,
        "invalid media IDs must fail locally without issuing HTTP requests"
    );
}

#[test]
fn provider_maps_http_status_and_transport_errors_cleanly() {
    let cases = [
        (Ok(HttpResponse::new(404, "not found")), "not_found"),
        (Ok(HttpResponse::new(429, "rate limited")), "rate_limited"),
        (Ok(HttpResponse::new(500, "internal error")), "network"),
        (Err(HttpError::Timeout), "network"),
    ];

    for (response, expected) in cases {
        let fake = FakeHttpTransport::new();
        fake.push_response(response);
        let provider = make_provider(fake);

        let err = provider
            .resolve_stream("vid_err")
            .expect_err("HTTP/transport error must propagate cleanly");
        match expected {
            "not_found" => assert!(
                matches!(err, ProviderError::NotFound { .. }),
                "expected NotFound, got {err:?}"
            ),
            "rate_limited" => assert!(
                matches!(err, ProviderError::RateLimited { .. }),
                "expected RateLimited, got {err:?}"
            ),
            _ => assert!(
                matches!(err, ProviderError::Network { .. }),
                "expected Network, got {err:?}"
            ),
        }
    }
}

#[test]
fn host_scoped_http_blocks_disallowed_host_before_transport() {
    let fake = FakeHttpTransport::new();
    let restrictive = HostPolicy::from_allowed_hosts(["example.invalid"]);
    let provider = YouTubeProvider::new(HostScopedHttp::new(fake.clone(), restrictive));

    let catalog_err = provider
        .fetch_catalog("rust")
        .expect_err("disallowed host must fail fetch_catalog");
    assert!(
        matches!(catalog_err, ProviderError::Network { .. }),
        "expected Network error from HostDenied, got {catalog_err:?}"
    );

    let stream_err = provider
        .resolve_stream("vid_vod_720")
        .expect_err("disallowed host must fail resolve_stream");
    assert!(
        matches!(stream_err, ProviderError::Network { .. }),
        "expected Network error from HostDenied, got {stream_err:?}"
    );

    assert_eq!(
        fake.request_count(),
        0,
        "HostScopedHttp must deny disallowed hosts before invoking inner transport"
    );
}

#[test]
fn fetch_epg_returns_not_found_for_youtube() {
    let provider = make_provider(FakeHttpTransport::new());
    let err = provider
        .fetch_epg("vid_live_hls", "2026-01-01")
        .expect_err("YouTube does not expose EPG");
    assert!(
        matches!(err, ProviderError::NotFound { .. }),
        "expected NotFound for fetch_epg, got {err:?}"
    );
}

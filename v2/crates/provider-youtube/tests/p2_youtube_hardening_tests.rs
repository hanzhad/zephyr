//! Failing `[test-writer]` acceptance tests for Wave 1 slice P2 (`provider-youtube`).
//!
//! Expected additions in `provider-youtube`:
//! 1. `YouTubeProvider::with_manifest_sink(self, sink: Arc<dyn contracts::data::AssetManifestSink>) -> Self`
//!    - Registers thumbnail URLs from `videoRenderer.thumbnail.thumbnails` (only when host is
//!      allowed by `HostPolicy::from_allowed_hosts(caps.allowed_asset_hosts)`) into `sink`
//!      with `AssetVariant::Poster`, and sets `MediaItem::poster_asset = Some(asset_id)`.
//! 2. `resolve_stream` returns `Err(ProviderError::DrmUnsupported { scheme: DrmScheme::Widevine })`
//!    immediately (single HTTP call, zero hang) when `streamingData.drmFamilies` or format
//!    `drmFamilies` advertises `"WIDEVINE"`.
//! 3. `resolve_stream` parses the `expire=<epoch_sec>` query parameter from the selected stream
//!    URI (VOD format URL or live `hlsManifestUrl`) into `ResolvedStream::expires_at_epoch_sec`.
//! 4. `YouTubeProvider` works with `HostScopedHttp` allowlist enforcement and exposes the exact
//!    YouTube host allowlist (`www.youtube.com`, `i.ytimg.com`, `*.googlevideo.com`).
//!
//! All tests run strictly offline via DI. Zero raw tokens, zero `#[ignore]`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use contracts::common::{AssetId, AssetVariant};
use contracts::data::AssetManifestSink;
use contracts::provider::{DrmScheme, MediaProvider, ProviderError};
use http_port::fake::FakeHttpTransport;
use http_port::{HostPolicy, HostScopedHttp, HttpMethod, HttpResponse};
use provider_youtube::YouTubeProvider;

const YT_SEARCH_WITH_THUMBNAILS_JSON: &str = r#"{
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
                      "videoId": "vid_with_thumb",
                      "title": { "simpleText": "Thumbnail Video" },
                      "lengthText": { "simpleText": "05:00" },
                      "thumbnail": {
                        "thumbnails": [
                          { "url": "https://i.ytimg.com/vi/vid_with_thumb/hqdefault.jpg" }
                        ]
                      }
                    }
                  },
                  {
                    "videoRenderer": {
                      "videoId": "vid_no_thumb",
                      "title": { "simpleText": "No Thumbnail Video" },
                      "lengthText": { "simpleText": "02:30" }
                    }
                  },
                  {
                    "videoRenderer": {
                      "videoId": "vid_bad_host_thumb",
                      "title": { "simpleText": "Disallowed Thumbnail Host" },
                      "lengthText": { "simpleText": "03:00" },
                      "thumbnail": {
                        "thumbnails": [
                          { "url": "https://evil.example/vi/vid_bad_host_thumb/hqdefault.jpg" }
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

const YT_WIDEVINE_STREAMING_DATA_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "OK"
  },
  "videoDetails": {
    "videoId": "vid_drm_widevine",
    "title": "Protected Movie",
    "isLiveContent": false
  },
  "streamingData": {
    "drmFamilies": ["WIDEVINE"],
    "formats": [
      {
        "itag": 22,
        "url": "https://rr1.googlevideo.com/videoplayback?id=drm&expire=1735689600",
        "mimeType": "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"",
        "width": 1280,
        "height": 720,
        "bitrate": 2000000
      }
    ]
  }
}"#;

const YT_WIDEVINE_FORMAT_ONLY_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "OK"
  },
  "videoDetails": {
    "videoId": "vid_drm_fmt",
    "title": "Protected Format Movie",
    "isLiveContent": false
  },
  "streamingData": {
    "formats": [
      {
        "itag": 22,
        "drmFamilies": ["WIDEVINE"],
        "url": "https://rr1.googlevideo.com/videoplayback?id=drmfmt&expire=1735689600",
        "mimeType": "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"",
        "width": 1280,
        "height": 720,
        "bitrate": 2000000
      }
    ]
  }
}"#;

const YT_VOD_WITH_EXPIRE_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "OK"
  },
  "videoDetails": {
    "videoId": "vid_expire",
    "title": "Expiring VOD",
    "isLiveContent": false
  },
  "streamingData": {
    "formats": [
      {
        "itag": 22,
        "url": "https://rr1.googlevideo.com/videoplayback?id=vod&not_expire=111&expire=1735689600&sig=abc",
        "mimeType": "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"",
        "width": 1280,
        "height": 720,
        "bitrate": 2000000
      }
    ]
  }
}"#;

const YT_LIVE_HLS_WITH_EXPIRE_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "OK"
  },
  "videoDetails": {
    "videoId": "vid_live_expire",
    "title": "Expiring Live",
    "isLiveContent": true
  },
  "streamingData": {
    "hlsManifestUrl": "https://manifest.googlevideo.com/api/manifest/hls_variant/playlist.m3u8?expire=1735693200&sparams=expire"
  }
}"#;

const YT_VOD_WITH_INVALID_EXPIRE_JSON: &str = r#"{
  "playabilityStatus": {
    "status": "OK"
  },
  "videoDetails": {
    "videoId": "vid_bad_expire",
    "title": "Malformed Expire VOD",
    "isLiveContent": false
  },
  "streamingData": {
    "formats": [
      {
        "itag": 22,
        "url": "https://rr1.googlevideo.com/videoplayback?id=vod&expire=not_a_number",
        "mimeType": "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"",
        "width": 1280,
        "height": 720,
        "bitrate": 2000000
      }
    ]
  }
}"#;

#[derive(Default)]
struct RecordingManifestSink {
    entries: Mutex<Vec<(AssetId, AssetVariant, String)>>,
}

impl RecordingManifestSink {
    fn entries(&self) -> Vec<(AssetId, AssetVariant, String)> {
        self.entries.lock().expect("manifest sink lock").clone()
    }
}

impl AssetManifestSink for RecordingManifestSink {
    fn register_url(&self, id: &AssetId, variant: AssetVariant, url: &str) {
        self.entries
            .lock()
            .expect("manifest sink lock")
            .push((id.clone(), variant, url.to_string()));
    }
}

fn make_provider(fake: FakeHttpTransport) -> YouTubeProvider<HostScopedHttp<FakeHttpTransport>> {
    let policy = HostPolicy::from_allowed_hosts([
        "www.youtube.com",
        "i.ytimg.com",
        "*.googlevideo.com",
    ]);
    YouTubeProvider::new(HostScopedHttp::new(fake, policy))
}

#[test]
fn host_scoped_http_allowlist_enforced_for_youtube_provider() {
    let probe = make_provider(FakeHttpTransport::new());
    let caps = probe.capabilities();
    let policy = HostPolicy::from_allowed_hosts(caps.allowed_asset_hosts.clone());

    assert!(policy.allows_url("https://www.youtube.com/youtubei/v1/player"));
    assert!(policy.allows_url("https://i.ytimg.com/vi/abc/hqdefault.jpg"));
    assert!(policy.allows_url("https://rr1.googlevideo.com/videoplayback?id=1"));
    assert!(!policy.allows_url("https://evil.example/videoplayback?id=1"));
    assert!(!policy.allows_url("https://googlevideo.com.evil.example/videoplayback"));

    let fake = FakeHttpTransport::new();
    let denied_policy = HostPolicy::from_allowed_hosts(["i.ytimg.com"]);
    let provider = YouTubeProvider::new(HostScopedHttp::new(fake.clone(), denied_policy));

    let err = provider
        .resolve_stream("vid_vod_720")
        .expect_err("HostScopedHttp must deny www.youtube.com when absent from allowlist");
    assert!(
        matches!(err, ProviderError::Network { .. }),
        "expected Network error on HostDenied, got {err:?}"
    );
    assert_eq!(
        fake.request_count(),
        0,
        "denied host must never reach inner transport"
    );
}

#[test]
fn resolve_stream_fails_fast_with_drm_unsupported_on_widevine_drm_families() {
    for (label, body) in [
        ("streamingData.drmFamilies", YT_WIDEVINE_STREAMING_DATA_JSON),
        ("format.drmFamilies", YT_WIDEVINE_FORMAT_ONLY_JSON),
    ] {
        let fake = FakeHttpTransport::new();
        fake.stub_matching(
            HttpMethod::Post,
            "/youtubei/v1/player",
            Ok(HttpResponse::new(200, body)),
        );
        let provider = make_provider(fake.clone());

        let started = Instant::now();
        let err = provider
            .resolve_stream("vid_drm_widevine")
            .expect_err("Widevine DRM response must fail with DrmUnsupported");
        let elapsed = started.elapsed();

        assert_eq!(
            err,
            ProviderError::DrmUnsupported {
                scheme: DrmScheme::Widevine,
            },
            "unexpected error for {label}"
        );
        assert_eq!(
            fake.request_count(),
            1,
            "Widevine fail-fast for {label} must not retry"
        );
        assert!(
            elapsed < Duration::from_millis(500),
            "Widevine fail-fast for {label} must not hang (elapsed={elapsed:?})"
        );
    }
}

#[test]
fn resolve_stream_parses_expire_query_param_for_vod_and_live() {
    let fake_vod = FakeHttpTransport::new();
    fake_vod.stub_matching(
        HttpMethod::Post,
        "/youtubei/v1/player",
        Ok(HttpResponse::new(200, YT_VOD_WITH_EXPIRE_JSON)),
    );
    let vod = make_provider(fake_vod)
        .resolve_stream("vid_expire")
        .expect("VOD stream with expire= must resolve");
    assert_eq!(
        vod.expires_at_epoch_sec,
        Some(1_735_689_600),
        "must parse exact expire= query param and ignore not_expire="
    );

    let fake_live = FakeHttpTransport::new();
    fake_live.stub_matching(
        HttpMethod::Post,
        "/youtubei/v1/player",
        Ok(HttpResponse::new(200, YT_LIVE_HLS_WITH_EXPIRE_JSON)),
    );
    let live = make_provider(fake_live)
        .resolve_stream("vid_live_expire")
        .expect("live HLS stream with expire= must resolve");
    assert!(live.is_live);
    assert_eq!(
        live.expires_at_epoch_sec,
        Some(1_735_693_200),
        "must parse expire= query param from hlsManifestUrl"
    );

    let fake_invalid = FakeHttpTransport::new();
    fake_invalid.stub_matching(
        HttpMethod::Post,
        "/youtubei/v1/player",
        Ok(HttpResponse::new(200, YT_VOD_WITH_INVALID_EXPIRE_JSON)),
    );
    let invalid = make_provider(fake_invalid)
        .resolve_stream("vid_bad_expire")
        .expect("invalid expire= must not fail stream resolution");
    assert_eq!(
        invalid.expires_at_epoch_sec, None,
        "non-numeric expire= must yield None"
    );
}

#[test]
fn fetch_catalog_registers_allowed_thumbnail_in_manifest_sink_and_sets_poster_asset() {
    let fake = FakeHttpTransport::new();
    fake.stub_matching(
        HttpMethod::Post,
        "/youtubei/v1/search",
        Ok(HttpResponse::new(200, YT_SEARCH_WITH_THUMBNAILS_JSON)),
    );
    let sink = Arc::new(RecordingManifestSink::default());
    let sink_trait: Arc<dyn AssetManifestSink> = sink.clone();
    let provider = make_provider(fake).with_manifest_sink(sink_trait);

    let items = provider
        .fetch_catalog("thumbnails")
        .expect("fetch_catalog with manifest sink must succeed");
    assert_eq!(items.len(), 3);

    let with_thumb = items
        .iter()
        .find(|item| item.id == "vid_with_thumb")
        .expect("vid_with_thumb must be present");
    let asset_id = with_thumb
        .poster_asset
        .as_ref()
        .expect("vid_with_thumb must set poster_asset: Some(...)");
    assert!(!asset_id.0.is_empty(), "poster AssetId must be non-empty");

    let no_thumb = items
        .iter()
        .find(|item| item.id == "vid_no_thumb")
        .expect("vid_no_thumb must be present");
    assert_eq!(
        no_thumb.poster_asset, None,
        "item without thumbnail must leave poster_asset as None"
    );

    let bad_host = items
        .iter()
        .find(|item| item.id == "vid_bad_host_thumb")
        .expect("vid_bad_host_thumb must be present");
    assert_eq!(
        bad_host.poster_asset, None,
        "item with disallowed thumbnail host must not set poster_asset"
    );

    let registered = sink.entries();
    assert_eq!(
        registered.len(),
        1,
        "only the allowlisted thumbnail URL must be registered in AssetManifestSink"
    );
    assert_eq!(&registered[0].0, asset_id);
    assert_eq!(registered[0].1, AssetVariant::Poster);
    assert_eq!(
        registered[0].2,
        "https://i.ytimg.com/vi/vid_with_thumb/hqdefault.jpg"
    );
}

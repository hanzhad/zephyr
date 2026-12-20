use serde_json::{Value, json};
use tvos_app_youtube::stream_extractor::{
    InnertubePlayerHttp, StreamExtractError, StreamKind, StreamPreferences, build_player_request,
    extract_stream, parse_player_response,
};

struct FixturePlayerHttp {
    status: u16,
    body: Value,
}

impl InnertubePlayerHttp for FixturePlayerHttp {
    fn post_player(&self, _url: &str, _body: &Value) -> Result<(u16, Value), StreamExtractError> {
        Ok((self.status, self.body.clone()))
    }
}

fn recorded_progressive_and_adaptive_fixture() -> Value {
    json!({
        "playabilityStatus": {
            "status": "OK"
        },
        "videoDetails": {
            "videoId": "dQw4w9WgXcQ",
            "title": "Sample 720p H264 Clip",
            "lengthSeconds": "213",
            "isLiveContent": false
        },
        "streamingData": {
            "formats": [
                {
                    "itag": 18,
                    "url": "https://rr1.googlevideo.example/videoplayback?itag=18",
                    "mimeType": "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
                    "width": 640,
                    "height": 360,
                    "bitrate": 500000
                }
            ],
            "adaptiveFormats": [
                {
                    "itag": 137,
                    "url": "https://rr1.googlevideo.example/videoplayback?itag=137",
                    "mimeType": "video/mp4; codecs=\"avc1.640028\"",
                    "width": 1920,
                    "height": 1080,
                    "bitrate": 4000000
                },
                {
                    "itag": 247,
                    "url": "https://rr1.googlevideo.example/videoplayback?itag=247",
                    "mimeType": "video/webm; codecs=\"vp9\"",
                    "width": 1280,
                    "height": 720,
                    "bitrate": 1600000
                },
                {
                    "itag": 136,
                    "url": "https://rr1.googlevideo.example/videoplayback?itag=136",
                    "mimeType": "video/mp4; codecs=\"avc1.4d401f\"",
                    "width": 1280,
                    "height": 720,
                    "bitrate": 1400000
                },
                {
                    "itag": 140,
                    "url": "https://rr1.googlevideo.example/videoplayback?itag=140",
                    "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                    "bitrate": 128000
                },
                {
                    "itag": 251,
                    "url": "https://rr1.googlevideo.example/videoplayback?itag=251",
                    "mimeType": "audio/webm; codecs=\"opus\"",
                    "bitrate": 160000
                }
            ]
        }
    })
}

#[test]
fn prefers_720p_h264_adaptive_with_audio_for_rpi_default() {
    let http = FixturePlayerHttp {
        status: 200,
        body: recorded_progressive_and_adaptive_fixture(),
    };

    let resolved = extract_stream(&http, "dQw4w9WgXcQ", StreamPreferences::default())
        .expect("should resolve 720p H.264 adaptive stream");

    assert_eq!(resolved.video_id, "dQw4w9WgXcQ");
    assert_eq!(resolved.title, "Sample 720p H264 Clip");
    assert_eq!(resolved.kind, StreamKind::Adaptive);
    assert_eq!(resolved.height, Some(720));
    assert!(resolved.video_mime.contains("avc1"));
    assert!(resolved.video_url.contains("itag=136"));
    assert!(
        resolved
            .audio_url
            .as_deref()
            .is_some_and(|u| u.contains("itag=140") || u.contains("itag=251"))
    );
    assert_eq!(resolved.duration_secs, Some(213));
    assert!(!resolved.is_live);
}

#[test]
fn prefers_progressive_when_720p_h264_progressive_is_available() {
    let fixture = json!({
        "playabilityStatus": { "status": "OK" },
        "videoDetails": {
            "videoId": "abc123XYZ_-",
            "title": "Muxed 720p",
            "lengthSeconds": "60",
            "isLiveContent": false
        },
        "streamingData": {
            "formats": [
                {
                    "itag": 22,
                    "url": "https://rr2.googlevideo.example/videoplayback?itag=22",
                    "mimeType": "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"",
                    "width": 1280,
                    "height": 720,
                    "bitrate": 1800000
                }
            ],
            "adaptiveFormats": [
                {
                    "itag": 136,
                    "url": "https://rr2.googlevideo.example/videoplayback?itag=136",
                    "mimeType": "video/mp4; codecs=\"avc1.4d401f\"",
                    "width": 1280,
                    "height": 720,
                    "bitrate": 1400000
                },
                {
                    "itag": 140,
                    "url": "https://rr2.googlevideo.example/videoplayback?itag=140",
                    "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                    "bitrate": 128000
                }
            ]
        }
    });

    let resolved = parse_player_response("abc123XYZ_-", &fixture, StreamPreferences::default())
        .expect("should select progressive 720p");

    assert_eq!(resolved.kind, StreamKind::Progressive);
    assert!(resolved.video_url.contains("itag=22"));
    assert!(resolved.audio_url.is_none());
    assert_eq!(resolved.height, Some(720));
}

#[test]
fn rejects_unplayable_invalid_video_id_and_http_errors() {
    let unplayable = json!({
        "playabilityStatus": {
            "status": "LOGIN_REQUIRED",
            "reason": "Sign in to confirm your age"
        }
    });
    let err = parse_player_response("dQw4w9WgXcQ", &unplayable, StreamPreferences::default())
        .unwrap_err();
    assert!(matches!(
        err,
        StreamExtractError::Unplayable { ref status, .. } if status == "LOGIN_REQUIRED"
    ));

    let http_err = FixturePlayerHttp {
        status: 429,
        body: json!({}),
    };
    let err = extract_stream(&http_err, "dQw4w9WgXcQ", StreamPreferences::default()).unwrap_err();
    assert!(matches!(err, StreamExtractError::Http(_)));

    let err = extract_stream(&http_err, "bad id/with spaces", StreamPreferences::default())
        .unwrap_err();
    assert!(matches!(err, StreamExtractError::InvalidVideoId(_)));

    let (endpoint, body) = build_player_request("dQw4w9WgXcQ");
    assert_eq!(endpoint, "player");
    assert_eq!(body["videoId"], "dQw4w9WgXcQ");
}

use std::collections::BTreeMap;

use serde_json::{Value, json};
use tvos_protocol::*;

fn make_snapshot() -> PlayerSnapshot {
    PlayerSnapshot {
        server_time_ms: 1_000_000,
        last_ack_tx_id: 0,
        mode: PlaybackMode::Live,
        channel_id: Some("ch_1".to_owned()),
        content_id: None,
        paused: false,
        speed: 1.0,
        position_ms: 1_000_000,
        buffered_ahead_ms: 4000,
        window: TimelineWindow {
            min_seek_ms: 900_000,
            max_seek_ms: 1_000_000,
            seekable: true,
        },
        source_app: None,
        program_id: None,
        episode_id: None,
        title: None,
        poster_uri: None,
        volume: None,
        muted: None,
        abr_cap: None,
        drm_protected: None,
    }
}

#[test]
fn core_event_welcome_matches_ts_fixture() {
    let mut player = make_snapshot();
    player.server_time_ms = 1_700_000_000_000;
    player.last_ack_tx_id = 4;
    player.channel_id = Some("ch_101".to_owned());
    player.position_ms = 1_700_000_000_000;
    player.buffered_ahead_ms = 4500;
    player.window = TimelineWindow {
        min_seek_ms: 1_699_900_000_000,
        max_seek_ms: 1_700_000_000_000,
        seekable: true,
    };
    player.source_app = Some(SourceApp::Sweettv);
    player.abr_cap = Some(AbrCap::P1080);

    let welcome = CoreEvent::welcome(
        player,
        vec![ChannelSummary {
            id: "ch_101".to_owned(),
            number: 1,
            title: "СТБ HD".to_owned(),
            logo_uri: "cache://logo/ch_101.webp".to_owned(),
            archive_hours: 168,
            categories: None,
            favourite: None,
        }],
    );

    let val = serde_json::to_value(&welcome).expect("serialize welcome");
    assert_eq!(val["type"], "WELCOME");
    assert_eq!(val["protocolVersion"], 1);
    assert_eq!(val["player"]["contentId"], Value::Null);
    assert_eq!(val["player"]["sourceApp"], "sweettv");
    assert_eq!(val["player"]["abrCap"], "1080p");
    assert!(val["player"].get("programId").is_none());
    assert!(val["channels"][0].get("categories").is_none());

    let parsed: CoreEvent = serde_json::from_value(val).expect("deserialize welcome");
    assert_eq!(parsed, welcome);
}

#[test]
fn all_core_events_round_trip() {
    let events = vec![
        CoreEvent::PlayerState {
            player: make_snapshot(),
        },
        CoreEvent::EpgSlice {
            channel_id: "ch_1".to_owned(),
            programs: vec![EpgProgram {
                id: "p1".to_owned(),
                channel_id: "ch_1".to_owned(),
                title: "News".to_owned(),
                subtitle: Some("Evening".to_owned()),
                start_ms: 1000,
                end_ms: 2000,
                poster_uri: None,
                can_archive: Some(true),
            }],
            request_id: Some(7),
            stale: Some(false),
            revalidating: Some(false),
            fetched_at_ms: Some(1_700_000_000_000),
        },
        CoreEvent::CommandError {
            tx_id: 9,
            code: CommandErrorCode::OutOfWindow,
            message: "Too old".to_owned(),
        },
        CoreEvent::CatalogSlice {
            source: SourceApp::Sweettv,
            section: "movies".to_owned(),
            folder_id: Some("f1".to_owned()),
            items: vec![VodCatalogItem {
                id: "m1".to_owned(),
                kind: VodKind::Movie,
                title: "Film".to_owned(),
                subtitle: None,
                description: None,
                poster_uri: "cache://poster/m1".to_owned(),
                banner_uri: None,
                duration_ms: Some(7_200_000),
                year: Some(2025),
                imdb: Some(8.2),
                channel_title: None,
                published_ms: None,
                view_count: None,
                is_live: None,
                episode_count: None,
                favourite: Some(true),
                seasons: None,
                channel_id: None,
                start_ms: None,
            }],
            total: 1,
            offset: 0,
            genres: Some(vec![CatalogMetaOption {
                id: "drama".to_owned(),
                label: "Drama".to_owned(),
            }]),
            sort_modes: None,
            categories: None,
            request_id: Some(11),
            filter: Some("drama".to_owned()),
            sort: Some("popular".to_owned()),
            query: None,
            stale: Some(false),
            revalidating: Some(false),
            fetched_at_ms: Some(1_700_000_000_000),
        },
        CoreEvent::QuickResumeList {
            capsules: vec![QuickResumeCapsule {
                app_id: SourceApp::Youtube,
                section: "subscriptions".to_owned(),
                filter: "all".to_owned(),
                focus_key: "v1".to_owned(),
                scroll_index: 3,
                nav_stack: vec![NavStackEntry {
                    key: "root".to_owned(),
                    title: "Subscriptions".to_owned(),
                }],
                media_ref: Some(MediaRef {
                    kind: MediaRefKind::Youtube,
                    id: "v1".to_owned(),
                    position_ms: 42_000,
                }),
                snapshot_uri: None,
                updated_at_ms: 1_700_000_000_000,
            }],
        },
        CoreEvent::CastState {
            cast: CastStateSnapshot {
                owner: CastOwner::Airplay,
                device_name: Some("iPhone".to_owned()),
                pin_code: Some("1234".to_owned()),
                app_name: None,
                since_ms: 5000,
            },
        },
        CoreEvent::OnboardingState {
            docs: vec![OnboardingDoc {
                v: 1,
                service: SourceApp::Youtube,
                flow: OnboardingFlow::Signin,
                state: OnboardingState::Active,
                kicker: None,
                title: LocalizedText {
                    tv: "Sign in".to_owned(),
                    phone: "Open link".to_owned(),
                },
                step: 0,
                steps: vec![OnboardingStepDoc {
                    id: "s1".to_owned(),
                    tv: "Step 1".to_owned(),
                    phone: "Tap".to_owned(),
                }],
                code: Some("KQX-7MD-P4W".to_owned()),
                link: Some("https://google.com/device".to_owned()),
                hint: None,
                warn: None,
                chips: Some(vec![vec![OnboardingChip {
                    t: "Code".to_owned(),
                    s: ChipState::Now,
                }]]),
                items: Some(vec![OnboardingItem {
                    id: "key".to_owned(),
                    label: "API Key".to_owned(),
                    s: ItemState::Ok,
                }]),
                round: Some(1),
                rounds: Some(2),
                expires_ms: 1_700_000_600_000,
            }],
        },
        CoreEvent::SystemState {
            system: SystemStateSnapshot {
                lang: LocaleCode::Uk,
                audio_out: AudioOutput::Hdmi,
                cec_state: CecPowerState::On,
                quality_cap: AbrCap::Unlimited,
                favourites: vec!["ch_1".to_owned()],
                resume_positions: BTreeMap::from([(
                    "m1".to_owned(),
                    ResumePosition {
                        position_ms: 1200,
                        duration_ms: 5000,
                        updated_at_ms: 9999,
                    },
                )]),
                yt_keys_configured: true,
                yt_signed_in: false,
                yt_profiles: None,
                active_yt_profile_id: None,
                yt_has_channel: Some(YtHasChannel::Unknown),
                sweettv_signed_in: true,
                device_ip: "127.0.0.1".to_owned(),
                network_kind: NetworkKind::Ethernet,
            },
        },
        CoreEvent::VodDetail {
            tx_id: 21,
            app_id: SourceApp::Sweettv,
            item: VodCatalogItem {
                id: "s1".to_owned(),
                kind: VodKind::Series,
                title: "Series".to_owned(),
                subtitle: None,
                description: Some("Full detail".to_owned()),
                poster_uri: "cache://poster/s1".to_owned(),
                banner_uri: None,
                duration_ms: None,
                year: Some(2025),
                imdb: None,
                channel_title: None,
                published_ms: None,
                view_count: None,
                is_live: None,
                episode_count: Some(8),
                favourite: None,
                seasons: None,
                channel_id: Some("ch_1".to_owned()),
                start_ms: Some(1_700_000_000_000),
            },
            stale: Some(false),
            revalidating: Some(false),
            fetched_at_ms: Some(1_700_000_000_000),
        },
        CoreEvent::TextInput {
            tx_id: 22,
            text: "МастерШеф".to_owned(),
            submit: true,
        },
    ];

    for ev in events {
        let json_str = serde_json::to_string(&ev).expect("serialize");
        let parsed: CoreEvent = serde_json::from_str(&json_str).expect("deserialize");
        assert_eq!(parsed, ev);
    }
}

#[test]
fn all_client_commands_and_navigation_keys_round_trip() {
    let cmds = vec![
        ClientCommand::PlayChannel {
            tx_id: 1,
            channel_id: "ch_1".to_owned(),
            start_timestamp_ms: Some(12345),
        },
        ClientCommand::SeekTo {
            tx_id: 2,
            target_ms: 55555,
        },
        ClientCommand::SetPaused {
            tx_id: 3,
            paused: true,
        },
        ClientCommand::SetSpeed {
            tx_id: 4,
            speed: PlaybackSpeed::X1_5,
        },
        ClientCommand::SubscribeEpg {
            channel_ids: vec!["ch_1".to_owned()],
            from_ms: 100,
            to_ms: 200,
            request_id: Some(3),
        },
        ClientCommand::KeyInput {
            key: NavigationKey::PlayPause,
            repeat: false,
        },
        ClientCommand::SetPreviewStream {
            enabled: true,
            fps: Some(PreviewFps::Fps15),
        },
        ClientCommand::PlayContent {
            tx_id: 5,
            source: ContentSource::Youtube,
            content_id: "abc".to_owned(),
            episode_id: None,
            start_offset_ms: Some(1000),
        },
        ClientCommand::StepProgram {
            tx_id: 6,
            direction: StepDirection::Next,
        },
        ClientCommand::StopPlayback { tx_id: 7 },
        ClientCommand::SetVolume {
            tx_id: 8,
            volume: Some(80.0),
            delta: None,
            muted: Some(false),
        },
        ClientCommand::ToggleFavourite {
            tx_id: 9,
            fav_key: "ch_1".to_owned(),
        },
        ClientCommand::SaveQuickResume {
            capsule: QuickResumeCapsule {
                app_id: SourceApp::Sweettv,
                section: "channels".to_owned(),
                filter: "all".to_owned(),
                focus_key: "ch_1".to_owned(),
                scroll_index: 0,
                nav_stack: vec![],
                media_ref: None,
                snapshot_uri: None,
                updated_at_ms: 1000,
            },
        },
        ClientCommand::LoadCatalog {
            source: SourceApp::Youtube,
            section: "search".to_owned(),
            folder_id: None,
            filter: None,
            sort: None,
            query: Some("rust".to_owned()),
            search_kind: Some(SearchKind::Video),
            offset: Some(0),
            limit: Some(20),
            request_id: Some(4),
        },
        ClientCommand::CastControl {
            tx_id: 10,
            action: CastControlAction::LaunchWebapp,
            app_name: Some(WebAppName::Netflix),
        },
        ClientCommand::CecControl {
            tx_id: 11,
            action: CecControlAction::Wake,
        },
        ClientCommand::OnboardingAction {
            tx_id: 12,
            service: SourceApp::Youtube,
            flow: OnboardingFlow::Keys,
            action: OnboardingActionKind::KeysValidated,
            step: Some(3),
            tick_id: None,
            checks: Some(YtKeyChecks {
                key: true,
                client_id: true,
                secret: true,
            }),
            credentials: None,
        },
        ClientCommand::SetSystemPref {
            tx_id: 13,
            lang: Some(LocaleCode::En),
            audio_out: Some(AudioOutput::Headphones),
            quality_cap: Some(AbrCap::P720),
            active_yt_profile_id: Some("p1".to_owned()),
        },
        ClientCommand::InjectMockFault {
            fault: MockFaultKind::NextCommandError,
            code: Some(CommandErrorCode::DrmFailed),
            latency_ms: Some(150),
        },
        ClientCommand::MockSimulateCast {
            owner: CastOwner::Miracast,
            app_name: None,
        },
        ClientCommand::LoadVodDetail {
            tx_id: 14,
            app_id: SourceApp::Sweettv,
            item_id: "503".to_owned(),
        },
        ClientCommand::SendText {
            tx_id: 15,
            text: "search query".to_owned(),
            submit: true,
        },
    ];

    for cmd in cmds {
        let s = serde_json::to_string(&cmd).expect("serialize cmd");
        let parsed = parse_client_command(&s).expect("parse cmd");
        assert_eq!(parsed, cmd);
    }

    assert_eq!(
        ClientCommand::LoadVodDetail {
            tx_id: 14,
            app_id: SourceApp::Sweettv,
            item_id: "503".to_owned(),
        }
        .tx_id(),
        Some(14)
    );
    assert_eq!(
        ClientCommand::SendText {
            tx_id: 15,
            text: "abc".to_owned(),
            submit: false,
        }
        .tx_id(),
        Some(15)
    );

    let send_text_default = parse_client_command(r#"{"type":"SEND_TEXT","txId":16,"text":"hello"}"#)
        .expect("SEND_TEXT without submit defaults submit=false");
    assert_eq!(
        send_text_default,
        ClientCommand::SendText {
            tx_id: 16,
            text: "hello".to_owned(),
            submit: false,
        }
    );

    let load_detail_val = serde_json::to_value(ClientCommand::LoadVodDetail {
        tx_id: 17,
        app_id: SourceApp::Youtube,
        item_id: "PL_1".to_owned(),
    })
    .unwrap();
    assert_eq!(load_detail_val["type"], "LOAD_VOD_DETAIL");
    assert_eq!(load_detail_val["txId"], 17);
    assert_eq!(load_detail_val["appId"], "youtube");
    assert_eq!(load_detail_val["itemId"], "PL_1");

    // Verify numeric speed serialization
    let speed1 = serde_json::to_value(ClientCommand::SetSpeed {
        tx_id: 1,
        speed: PlaybackSpeed::X1,
    })
    .unwrap();
    assert_eq!(speed1["speed"], json!(1));
    let speed2 = serde_json::to_value(ClientCommand::SetSpeed {
        tx_id: 1,
        speed: PlaybackSpeed::X2,
    })
    .unwrap();
    assert_eq!(speed2["speed"], json!(2));
}

#[test]
fn parse_client_command_preserves_tx_id_on_validation_failure() {
    let bad_speed = r#"{"type":"SET_SPEED","txId":42,"speed":3}"#;
    let err = parse_client_command(bad_speed).expect_err("speed 3 must fail");
    assert_eq!(err.tx_id, Some(42));
    assert_eq!(err.code, CommandErrorCode::InvalidCommand);
    assert!(matches!(
        err.to_core_event(),
        Some(CoreEvent::CommandError {
            tx_id: 42,
            code: CommandErrorCode::InvalidCommand,
            ..
        })
    ));

    let bad_json = r#"{"type":"SET_SPEED","txId":42"#;
    let err = parse_client_command(bad_json).expect_err("truncated JSON must fail");
    assert_eq!(err.tx_id, None);
    assert_eq!(err.to_core_event(), None);
}

#[test]
fn ack_tx_enforces_monotonic_tx_id_and_server_time() {
    let mut snap = make_snapshot();
    snap.ack_tx(5, 2_000_000);
    assert_eq!(snap.last_ack_tx_id, 5);
    assert_eq!(snap.server_time_ms, 2_000_000);

    // Out-of-order lower tx_id and timestamp must not regress counters
    snap.ack_tx(2, 1_500_000);
    assert_eq!(snap.last_ack_tx_id, 5);
    assert_eq!(snap.server_time_ms, 2_000_000);
}

#[test]
fn binary_touch_delta_vectors() {
    let encoded = encode_touch_delta(&TouchDeltaFrame {
        tap: true,
        phase_end: true,
        right_click: true,
        scroll: true,
        dx: -1234,
        dy: 4567,
    });
    assert_eq!(encoded[0], 0x01);
    assert_eq!(encoded[1], 0x0f);
    assert_eq!(i16::from_le_bytes([encoded[2], encoded[3]]), -1234);
    assert_eq!(i16::from_le_bytes([encoded[4], encoded[5]]), 4567);

    let decoded = decode_touch_delta(&encoded).unwrap();
    assert_eq!(
        decoded,
        TouchDeltaFrame {
            tap: true,
            phase_end: true,
            right_click: true,
            scroll: true,
            dx: -1234,
            dy: 4567,
        }
    );

    let clamped = encode_touch_delta_clamped(false, false, false, false, 99999.0, -99999.0).unwrap();
    assert_eq!(
        decode_touch_delta(&clamped).unwrap(),
        TouchDeltaFrame {
            tap: false,
            phase_end: false,
            right_click: false,
            scroll: false,
            dx: 32767,
            dy: -32768,
        }
    );

    assert!(encode_touch_delta_clamped(false, false, false, false, f64::NAN, 0.0).is_err());
    assert!(decode_touch_delta(&[]).is_err());
    assert!(decode_touch_delta(&[0; 5]).is_err());
    assert!(decode_touch_delta(&[0; 7]).is_err());
    assert!(decode_touch_delta(&[0x02, 0, 0, 0, 0, 0]).is_err());

    for mask in 0u8..16 {
        let frame = TouchDeltaFrame {
            tap: (mask & 0x01) != 0,
            phase_end: (mask & 0x02) != 0,
            right_click: (mask & 0x04) != 0,
            scroll: (mask & 0x08) != 0,
            dx: -32768,
            dy: 32767,
        };
        let bytes = encode_touch_delta(&frame);
        assert_eq!(bytes[1], mask);
        assert_eq!(decode_touch_delta(&bytes).unwrap(), frame);
    }
}

#[test]
fn binary_preview_frame_vectors() {
    let jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0xff, 0xd9];
    let encoded = encode_preview_frame(&PreviewFrame {
        drm_masked: true,
        timestamp_ms: 0x12345678,
        jpeg: jpeg.clone(),
    })
    .unwrap();
    assert_eq!(encoded.len(), 6 + jpeg.len());
    assert_eq!(encoded[0], 0x02);
    assert_eq!(encoded[1], 1);
    assert_eq!(
        u32::from_le_bytes([encoded[2], encoded[3], encoded[4], encoded[5]]),
        0x12345678
    );

    let decoded = decode_preview_frame(&encoded).unwrap();
    assert!(decoded.drm_masked);
    assert_eq!(decoded.timestamp_ms, 0x12345678);
    assert_eq!(decoded.jpeg, jpeg);

    assert!(decode_preview_frame(&[0x02, 0, 1, 0, 0, 0]).is_err());
    assert!(decode_preview_frame(&[0x01, 0, 1, 0, 0, 0, 0xff]).is_err());
    assert!(decode_preview_frame(&[0x02, 2, 1, 0, 0, 0, 0xff]).is_err());
    assert!(
        encode_preview_frame(&PreviewFrame {
            drm_masked: false,
            timestamp_ms: 100,
            jpeg: vec![],
        })
        .is_err()
    );
}

#[test]
fn timeline_math_and_archive_snap() {
    let live = make_snapshot();
    assert_eq!(compute_live_edge_ms(&live, 1_000_000, 1_002_500), 1_002_500);
    assert_eq!(
        compute_interpolated_position_ms(&live, 1_000_000, 1_002_500),
        1_002_500
    );

    let mut archive = make_snapshot();
    archive.mode = PlaybackMode::Archive;
    archive.position_ms = 990_000;
    archive.speed = 2.0;

    let programs = vec![
        EpgProgram {
            id: "p1".to_owned(),
            channel_id: "ch_1".to_owned(),
            title: "Prev".to_owned(),
            subtitle: None,
            start_ms: 900_000,
            end_ms: 960_000,
            poster_uri: None,
            can_archive: None,
        },
        EpgProgram {
            id: "p2".to_owned(),
            channel_id: "ch_1".to_owned(),
            title: "Now".to_owned(),
            subtitle: None,
            start_ms: 960_000,
            end_ms: 1_060_000,
            poster_uri: None,
            can_archive: None,
        },
        EpgProgram {
            id: "p3".to_owned(),
            channel_id: "ch_1".to_owned(),
            title: "Next".to_owned(),
            subtitle: None,
            start_ms: 1_060_000,
            end_ms: 1_120_000,
            poster_uri: None,
            can_archive: None,
        },
    ];

    let lagging = resolve_timeline_state(&archive, 1_000_000, 1_002_000, &programs);
    assert_eq!(lagging.effective_mode, PlaybackMode::Archive);
    assert_eq!(lagging.effective_speed, 2.0);
    assert_eq!(lagging.position_ms, 994_000);
    assert_eq!(lagging.live_edge_ms, 1_002_000);
    assert_eq!(lagging.lag_from_live_ms, 8_000);
    assert_eq!(lagging.current_program.as_ref().unwrap().id, "p2");

    let near = resolve_timeline_state(&archive, 1_000_000, 1_009_000, &programs);
    assert_eq!(near.effective_mode, PlaybackMode::Live);
    assert_eq!(near.effective_speed, 1.0);
    assert_eq!(near.lag_from_live_ms, 1_000);

    assert_eq!(format_duration_ms(0), "0:00");
    assert_eq!(format_duration_ms(65_000), "1:05");
    assert_eq!(format_duration_ms(-(3600 + 19 * 60 + 27) * 1000), "-1:19:27");
}

#[test]
fn cache_uri_and_secrets_and_i18n() {
    assert_eq!(
        resolve_cache_uri("https://example.com/a.jpg", None),
        "https://example.com/a.jpg"
    );
    assert_eq!(
        resolve_cache_uri("cache://logo/ch_104.webp", Some("http://192.168.1.14:8080/")),
        "http://192.168.1.14:8080/cache/logo/ch_104.webp"
    );
    let logo = resolve_cache_uri("cache://logo/ch_104.webp", None);
    assert!(logo.starts_with("data:image/svg+xml;utf8,"));

    assert!(contains_secret_pattern("AIzaSyDummyGoogleApiKey1234567890"));
    assert!(contains_secret_pattern("GOCSPX-abcDEF123456_secret"));
    assert!(contains_secret_pattern(
        "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9"
    ));
    assert!(contains_secret_pattern("ya29.a0AfH6SMBxDummyAccessToken"));
    assert!(contains_secret_pattern("1//0gDummyRefreshToken12345"));
    assert!(contains_secret_pattern(
        "1234567890-abc.apps.googleusercontent.com"
    ));
    assert!(!contains_secret_pattern("KQX-7MD-P4W"));
    assert!(!contains_secret_pattern("https://google.com/device"));
    assert!(!contains_secret_pattern("YouTube Sign-in"));
    assert!(!contains_secret_pattern(
        "https://sweet.tv/addDevice?connectCode=KQX7MD"
    ));
    assert!(!contains_secret_pattern(
        "https://cdn.example.com/hls/master.m3u8"
    ));
    assert!(!contains_secret_pattern(
        "https://cdn.example.com/vod/movie.mp4"
    ));

    // SWEET.TV GetLink stream URLs must be detected and redacted
    let getlink_movie = "https://api.sweet.tv/MovieService/GetLink.json?movie_id=1";
    let getlink_tv = "https://api.sweet.tv/TvService/GetLink.json?channel_id=101";
    let getlink_generic = "https://api.sweet.tv/v2/getlink?id=99";
    let getlink_rel = "MovieService/GetLink.json?movie_id=42";
    assert!(contains_secret_pattern(getlink_movie));
    assert!(contains_secret_pattern(getlink_tv));
    assert!(contains_secret_pattern(getlink_generic));
    assert!(contains_secret_pattern(getlink_rel));
    assert_eq!(
        redact_secret_patterns(&format!("url={getlink_movie}"), None),
        "url=[REDACTED]"
    );
    assert_eq!(redact_secret_patterns(getlink_tv, None), "[REDACTED]");

    assert!(is_sensitive_field_name("apiKey"));
    assert!(is_sensitive_field_name("clientSecret"));
    assert!(is_sensitive_field_name("token"));
    assert!(is_sensitive_field_name("password"));
    assert!(!is_sensitive_field_name("available_without_auth"));
    assert!(!is_sensitive_field_name("requires_auth"));
    assert!(!is_sensitive_field_name("needs_auth"));

    let dirty = json!({
        "service": "youtube",
        "title": { "tv": "Key AIzaSyDummyGoogleApiKey1234567890", "phone": "Secret GOCSPX-testSecret99" },
        "apiKey": "plain-secret-value",
        "requires_auth": true,
        "steps": [{ "id": "s1", "tv": "Bearer tok_abc12345", "phone": "Normal step text" }]
    });
    assert!(contains_secret_in_value(&dirty));
    let clean = sanitize_onboarding_input(&dirty);
    assert!(!contains_secret_pattern(&clean.to_string()));
    assert_eq!(clean["apiKey"], "[REDACTED]");
    assert_eq!(clean["requires_auth"], true);
    assert_eq!(clean["steps"][0]["phone"], "Normal step text");

    let safe = json!({
        "available_without_auth": true,
        "requires_auth": false,
        "needs_auth": false,
        "title": "Demo"
    });
    assert!(!contains_secret_in_value(&safe));

    assert_eq!(
        pluralize(LocaleCode::Ru, 1, "{n} канал|{n} канала|{n} каналов"),
        "1 канал"
    );
    assert_eq!(
        pluralize(LocaleCode::Ru, 2, "{n} канал|{n} канала|{n} каналов"),
        "2 канала"
    );
    assert_eq!(
        pluralize(LocaleCode::Ru, 11, "{n} канал|{n} канала|{n} каналов"),
        "11 каналов"
    );
    assert_eq!(
        pluralize(LocaleCode::Uk, 24, "{n} канал|{n} канали|{n} каналів"),
        "24 канали"
    );
}

#[test]
fn traits_are_object_safe() {
    fn _assert_object_safe(
        _img: &dyn ImageProvider,
        _arb: &dyn DisplayArbitrator,
        _cast: &dyn CastBridge,
        _player: &dyn PlayerController,
    ) {
    }
}

#[test]
fn host_event_serializes_core_and_key_input() {
    let key_ev = TvOsHostEvent::key_input(NavigationKey::Ok, false);
    let val = serde_json::to_value(&key_ev).unwrap();
    assert_eq!(val["type"], "KEY_INPUT");
    assert_eq!(val["key"], "OK");
    assert_eq!(val["repeat"], false);

    let core_ev = TvOsHostEvent::from(CoreEvent::PlayerState {
        player: make_snapshot(),
    });
    let val = serde_json::to_value(&core_ev).unwrap();
    assert_eq!(val["type"], "PLAYER_STATE");
}

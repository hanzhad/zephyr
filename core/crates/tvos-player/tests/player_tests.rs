use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use tvos_player::{
    COALESCE_WINDOW_MS, DrmVideoPlane, FAILOVER_COOLDOWN_MS, HEALTHY_RESET_MS,
    HeadlessPlaneBackend, KmsPlaneBackend, MAX_FAILOVERS, MpvConfig, MpvEngine, PipGeometry,
    PlaneError, PlaneMode, SEEK_GRACE_MS, STALL_TIMEOUT_MS, STARTUP_GRACE_MS, SeekCoalescer,
    SeekDirection, StreamProtocol, DvrPlayerController, WatchdogAction, WatchdogState,
    WvDecrypter, WvError, evaluate_live_edge_reset, parse_hls_master, parse_stream_link_response,
    select_hls_variant,
};
use tvos_protocol::{
    AbrCap, ChannelSummary, ClientCommand, CommandErrorCode, ContentSource, EpgProgram,
    PlaybackMode, PlaybackSpeed, PlayerControlError, PlayerController, StepDirection,
    VodCatalogItem, VodEpisode, VodKind, VodSeason,
};

#[test]
fn libmpv_headless_lifecycle_speed_abr_cap_and_seek() {
    let mut mpv = MpvEngine::new(MpvConfig::headless()).expect("create headless libmpv");
    assert!(mpv.is_headless());
    assert_eq!(mpv.get_string_property("vo").unwrap(), "null");
    assert_eq!(mpv.get_string_property("ao").unwrap(), "null");
    assert_eq!(mpv.get_string_property("hwdec").unwrap(), "auto-safe");
    assert_eq!(mpv.get_string_property("cache").unwrap(), "yes");
    assert_eq!(mpv.get_double_property("cache-secs").unwrap(), 15.0);
    let af = mpv.active_audio_filter().to_owned();
    assert!(
        af == "scaletempo2" || af == "scaletempo",
        "unexpected audio filter: {af}"
    );
    assert_eq!(mpv.abr_cap(), AbrCap::P1080);
    assert!(!mpv.high_speed_offload());

    // Speed 1.5 -> AbrCap::P720 + offload properties
    mpv.set_speed(1.5).expect("set speed 1.5");
    assert!((mpv.get_double_property("speed").unwrap() - 1.5).abs() < 1e-6);
    assert_eq!(mpv.abr_cap(), AbrCap::P720);
    assert!(mpv.high_speed_offload());
    assert_eq!(mpv.get_string_property("hls-bitrate").unwrap(), "4000000");
    assert_eq!(mpv.get_string_property("framedrop").unwrap(), "vo");
    assert_eq!(
        mpv.get_string_property("vd-lavc-skiploopfilter").unwrap(),
        "nonref"
    );
    assert_eq!(
        mpv.get_string_property("vd-lavc-skipframe").unwrap(),
        "nonref"
    );

    // Speed 2.0 -> remains AbrCap::P720 + offload
    mpv.set_speed(2.0).expect("set speed 2.0");
    assert!((mpv.get_double_property("speed").unwrap() - 2.0).abs() < 1e-6);
    assert_eq!(mpv.abr_cap(), AbrCap::P720);
    assert!(mpv.high_speed_offload());

    // Speed 1.25 -> boundary restores base cap & disables offload
    mpv.set_speed(1.25).expect("set speed 1.25");
    assert!((mpv.get_double_property("speed").unwrap() - 1.25).abs() < 1e-6);
    assert_eq!(mpv.abr_cap(), AbrCap::P1080);
    assert!(!mpv.high_speed_offload());
    assert_eq!(mpv.get_string_property("framedrop").unwrap(), "no");

    // Seek updates tracked position cleanly in headless mode, and drop destroys handle cleanly
    mpv.seek_ms(42_500).expect("seek_ms");
    assert_eq!(mpv.position_ms(), Some(42_500));
    drop(mpv);
}

#[test]
fn wvdecrypter_clearkey_roundtrip_and_drm_error_mapping() {
    let key = [
        0x10, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
        0x01,
    ];
    let iv_16 = [
        0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6, 0x07, 0x18, 0x29, 0x3a, 0x4b, 0x5c, 0x6d, 0x7e, 0x8f,
        0x90,
    ];
    let iv_8 = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08];
    let plaintext = b"SWEET.TV Widevine L3 sample H.264 NAL payload";

    let mut enc = WvDecrypter::new_test_decryptor().expect("open test decryptor");
    enc.set_key_iv(&key, &iv_16).expect("set 16-byte key & IV");
    let cipher = enc.decrypt(plaintext).expect("encrypt sample");
    assert_ne!(cipher.as_slice(), plaintext);

    let mut dec = WvDecrypter::new_test_decryptor().expect("open second test decryptor");
    dec.set_key_iv(&key, &iv_16).expect("set matching key & IV");
    let recovered = dec.decrypt(&cipher).expect("decrypt sample");
    assert_eq!(recovered.as_slice(), plaintext);

    // 8-byte IV also supported
    dec.set_key_iv(&key, &iv_8).expect("set 8-byte IV");
    let cipher_8 = dec.decrypt(plaintext).expect("encrypt with 8-byte IV");
    let recovered_8 = dec.decrypt(&cipher_8).expect("decrypt with 8-byte IV");
    assert_eq!(recovered_8.as_slice(), plaintext);

    // Validation failures must map to CommandErrorCode::DrmFailed
    let mut bad = WvDecrypter::new_test_decryptor().unwrap();
    let err_unset = bad.decrypt(b"abc").unwrap_err();
    assert_eq!(err_unset, WvError::KeyNotSet);
    assert_eq!(
        PlayerControlError::from(err_unset).code,
        CommandErrorCode::DrmFailed
    );

    let err_short_key = bad.set_key_iv(&[1, 2, 3], &iv_16).unwrap_err();
    assert!(matches!(err_short_key, WvError::InvalidKey(_)));
    assert_eq!(
        PlayerControlError::from(err_short_key).code,
        CommandErrorCode::DrmFailed
    );

    let err_zero_key = bad.set_key_iv(&[0u8; 16], &iv_16).unwrap_err();
    assert!(matches!(err_zero_key, WvError::InvalidKey(_)));
    assert_eq!(
        PlayerControlError::from(err_zero_key).code,
        CommandErrorCode::DrmFailed
    );

    let err_bad_iv = bad.set_key_iv(&key, &[1, 2, 3, 4]).unwrap_err();
    assert!(matches!(err_bad_iv, WvError::InvalidIv(_)));
    assert_eq!(
        PlayerControlError::from(err_bad_iv).code,
        CommandErrorCode::DrmFailed
    );

    bad.set_key_iv(&key, &iv_16).unwrap();
    let err_empty = bad.decrypt(&[]).unwrap_err();
    assert!(matches!(err_empty, WvError::InvalidBuffer(_)));
    assert_eq!(
        PlayerControlError::from(err_empty).code,
        CommandErrorCode::DrmFailed
    );

    let mut small_out = [0u8; 2];
    let err_small = bad.decrypt_into(b"12345", &mut small_out).unwrap_err();
    assert!(matches!(err_small, WvError::InvalidBuffer(_)));
    assert_eq!(
        PlayerControlError::from(err_small).code,
        CommandErrorCode::DrmFailed
    );

    // Widevine dlopen missing path & non-CDM shared library
    let err_missing = WvDecrypter::open_widevine(Path::new("/nonexistent/libwidevinecdm.so"))
        .err()
        .expect("missing CDM path must fail");
    assert!(matches!(err_missing, WvError::CdmNotFound(_)));
    assert_eq!(
        PlayerControlError::from(err_missing).code,
        CommandErrorCode::DrmFailed
    );

    let non_cdm_so = [
        "/lib/x86_64-linux-gnu/libm.so.6",
        "/usr/lib/x86_64-linux-gnu/libm.so.6",
        "/lib/aarch64-linux-gnu/libm.so.6",
        "/usr/lib/aarch64-linux-gnu/libm.so.6",
        "/usr/lib/libm.so.6",
        "/usr/lib64/libm.so.6",
    ]
    .into_iter()
    .map(Path::new)
    .find(|p| p.exists())
    .expect("expected a system libm.so.6 shared library on Linux");
    let err_sym = WvDecrypter::open_widevine(non_cdm_so)
        .err()
        .expect("libm.so.6 lacks Widevine CDM symbols");
    assert_eq!(err_sym, WvError::CdmSymbolMissing);
    assert_eq!(
        PlayerControlError::from(err_sym).code,
        CommandErrorCode::DrmFailed
    );
}

#[test]
fn drm_video_plane_pip_transitions_and_single_decoder_flag() {
    let plane = HeadlessPlaneBackend::new();
    assert_eq!(plane.state(), PlaneMode::Hidden);
    assert!(!plane.single_decoder_poster_only());

    plane.set_fullscreen().unwrap();
    assert_eq!(plane.state(), PlaneMode::Fullscreen);
    assert!(plane.single_decoder_poster_only());

    let pip = PipGeometry::DEFAULT_1080P;
    assert_eq!(
        pip,
        PipGeometry {
            x: 1408,
            y: 778,
            width: 480,
            height: 270,
        }
    );
    plane.set_pip(pip).unwrap();
    assert_eq!(plane.state(), PlaneMode::Pip(pip));
    assert!(plane.single_decoder_poster_only());

    plane.set_fullscreen().unwrap();
    assert_eq!(plane.state(), PlaneMode::Fullscreen);
    assert!(plane.single_decoder_poster_only());

    plane.hide().unwrap();
    assert_eq!(plane.state(), PlaneMode::Hidden);
    assert!(!plane.single_decoder_poster_only());

    assert_eq!(
        plane.history(),
        vec![
            PlaneMode::Hidden,
            PlaneMode::Fullscreen,
            PlaneMode::Pip(pip),
            PlaneMode::Fullscreen,
            PlaneMode::Hidden,
        ]
    );

    let bad_geom = plane.set_pip(PipGeometry {
        x: 0,
        y: 0,
        width: 0,
        height: 270,
    });
    assert!(matches!(bad_geom, Err(PlaneError::InvalidGeometry { .. })));

    let kms_err = KmsPlaneBackend::open("/dev/dri/nonexistent_card99", 1).unwrap_err();
    assert!(matches!(kms_err, PlaneError::OpenFailed { .. }));
}

#[test]
fn seek_coalescer_600ms_tv_vs_vod_steps() {
    let mut sc = SeekCoalescer::default();
    assert_eq!(sc.window_ms(), COALESCE_WINDOW_MS);
    assert_eq!(COALESCE_WINDOW_MS, 600);

    // TV Right: +60 -> +180 -> +300 -> +300
    assert_eq!(sc.push(SeekDirection::Right, 10_000, false), 60);
    assert_eq!(sc.flush(10_599, false), None);
    assert_eq!(sc.push(SeekDirection::Right, 10_300, false), 240);
    assert_eq!(sc.push(SeekDirection::Right, 10_500, false), 540);
    assert_eq!(sc.push(SeekDirection::Right, 10_700, false), 840);
    assert_eq!(sc.flush(11_299, false), None);
    assert_eq!(sc.flush(11_300, false), Some(840));
    assert!(!sc.has_pending());

    // TV Left: -15 -> -60 -> -60
    assert_eq!(sc.push(SeekDirection::Left, 20_000, false), -15);
    assert_eq!(sc.push(SeekDirection::Left, 20_200, false), -75);
    assert_eq!(sc.push(SeekDirection::Left, 20_400, false), -135);
    assert_eq!(sc.flush(21_000, false), Some(-135));

    // VOD Right +30 / Left -10
    assert_eq!(sc.push(SeekDirection::Right, 30_000, true), 30);
    assert_eq!(sc.push(SeekDirection::Right, 30_200, true), 60);
    assert_eq!(sc.flush(30_800, false), Some(60));
    assert_eq!(sc.push(SeekDirection::Left, 40_000, true), -10);
    assert_eq!(sc.push(SeekDirection::Left, 40_200, true), -20);
    assert_eq!(sc.flush(40_800, false), Some(-20));
}

#[test]
fn watchdog_startup_grace_seek_grace_stall_cooldown_mirrors_and_healthy_reset() {
    assert_eq!(STARTUP_GRACE_MS, 30_000);
    assert_eq!(SEEK_GRACE_MS, 15_000);
    assert_eq!(STALL_TIMEOUT_MS, 8_000);
    assert_eq!(FAILOVER_COOLDOWN_MS, 6_000);
    assert_eq!(HEALTHY_RESET_MS, 30_000);
    assert_eq!(MAX_FAILOVERS, 3);

    // 30s initial startup grace before av_started
    let mut wd = WatchdogState::new(0);
    assert_eq!(wd.evaluate(0, 0, false, false, 3_600_000).action, WatchdogAction::Ok);
    assert_eq!(
        wd.evaluate(0, 29_999, false, false, 3_600_000).action,
        WatchdogAction::Ok
    );

    // Once AV started at t=30_000, 15s seek grace prevents stall until 45_000 + 8_000
    wd.notify_av_started(30_000);
    wd.notify_seek(120_000, 30_000);
    assert_eq!(
        wd.evaluate(120_000, 44_999, false, false, 3_600_000).action,
        WatchdogAction::Ok
    );
    assert_eq!(
        wd.evaluate(120_000, 52_999, false, false, 3_600_000).action,
        WatchdogAction::Ok
    );
    // At t=53_000 (15s seek grace + 8s stall) -> Failover #1
    let d1 = wd.evaluate(120_000, 53_000, false, false, 3_600_000);
    assert_eq!(d1.action, WatchdogAction::Failover);
    assert_eq!(d1.failover_count, 1);
    assert_eq!(d1.resume_pos_ms, 120_000);

    // Within 6s cooldown -> Cooldown
    let cd = wd.evaluate(120_000, 58_999, false, true, 3_600_000);
    assert_eq!(cd.action, WatchdogAction::Cooldown);

    // Past 6s cooldown with truncated EOF -> Failover #2
    let d2 = wd.evaluate(120_000, 59_000, false, true, 3_600_000);
    assert_eq!(d2.action, WatchdogAction::Failover);
    assert_eq!(d2.failover_count, 2);

    // Healthy advancing for 30s resets failover_count to 0
    for sec in 1..30 {
        let step = wd.evaluate(
            120_000 + sec * 1_000,
            59_000 + sec * 1_000,
            false,
            false,
            3_600_000,
        );
        assert_eq!(step.failover_count, 2);
    }
    let reset = wd.evaluate(150_000, 89_000, false, false, 3_600_000);
    assert_eq!(reset.failover_count, 0);

    // Exhaust 3 mirrors -> 4th premature EOF gives up
    let mut t = 100_000;
    for expected_n in 1..=3 {
        let d = wd.evaluate(150_000, t, false, true, 3_600_000);
        assert_eq!(d.action, WatchdogAction::Failover);
        assert_eq!(d.failover_count, expected_n);
        t += 6_000;
    }
    let give_up = wd.evaluate(150_000, t, false, true, 3_600_000);
    assert_eq!(give_up.action, WatchdogAction::GiveUp);
    assert_eq!(give_up.failover_count, 3);
}

#[test]
fn hls_master_parse_and_variant_selection_honors_abr_caps() {
    let base = "https://edge1.sweet.tv/dvr/5/49/index.m3u8";
    let master_txt = "\
#EXTM3U
#EXT-X-VERSION:3
#EXT-X-STREAM-INF:BANDWIDTH=1200000,RESOLUTION=854x480
480p/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=2500000,RESOLUTION=1280x720
720p_low/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=3800000,RESOLUTION=1280x720
720p/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=6000000,RESOLUTION=1920x1080
/cdn/1080p/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=14000000,RESOLUTION=3840x2160
/cdn/2160p/index.m3u8
";
    let parsed = parse_hls_master(master_txt, base);
    assert!(parsed.is_master);
    assert!(!parsed.has_external_audio);
    assert_eq!(parsed.variants.len(), 5);

    assert_eq!(
        select_hls_variant(&parsed, AbrCap::P720).as_deref(),
        Some("https://edge1.sweet.tv/dvr/5/49/720p/index.m3u8")
    );
    // 1080p skips 4K/UHD
    assert_eq!(
        select_hls_variant(&parsed, AbrCap::P1080).as_deref(),
        Some("https://edge1.sweet.tv/cdn/1080p/index.m3u8")
    );
    // Unlimited allows 4K/UHD
    assert_eq!(
        select_hls_variant(&parsed, AbrCap::Unlimited).as_deref(),
        Some("https://edge1.sweet.tv/cdn/2160p/index.m3u8")
    );

    // External audio returns None (fallback to master)
    let ext_audio = "\
#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aac\",NAME=\"UK\",URI=\"audio.m3u8\"
#EXT-X-STREAM-INF:BANDWIDTH=3500000,RESOLUTION=1280x720,AUDIO=\"aac\"
720p/index.m3u8
";
    let parsed_ext = parse_hls_master(ext_audio, base);
    assert!(parsed_ext.has_external_audio);
    assert_eq!(select_hls_variant(&parsed_ext, AbrCap::P720), None);
}

#[test]
fn get_link_response_prioritizes_top_level_url_and_link_type_before_http_stream() {
    let payload = json!({
        "status": "OK",
        "url": "http://vodc6eu.sweet.tv/vod/3592/manifest.mpd",
        "link_type": "DASH",
        "scheme": "HTTP_HLS",
        "drm_type": "DRM_WIDEVINE",
        "license_url": "https://lic.sweet.tv/wv",
        "http_stream": {
            "host": { "address": "legacy.sweet.tv" },
            "url": "/legacy/index.m3u8"
        },
        "mirrors": [
            { "host": { "address": "mirror2.sweet.tv" }, "url": "/vod/3592/manifest.mpd" }
        ]
    });

    let resolved = parse_stream_link_response(&payload, &[], &["sweet.tv"]).expect("parse GetLink");
    assert_eq!(
        resolved.stream_url,
        "https://vodc6eu.sweet.tv/vod/3592/manifest.mpd"
    );
    assert_eq!(resolved.host, "vodc6eu.sweet.tv");
    assert_eq!(resolved.protocol, StreamProtocol::Mpd);
    assert!(resolved.drm_widevine);
    assert_eq!(
        resolved.license_url.as_deref(),
        Some("https://lic.sweet.tv/wv")
    );

    // Excluding primary host rotates to next candidate
    let rotated = parse_stream_link_response(&payload, &["vodc6eu.sweet.tv"], &["sweet.tv"]).expect("mirror rotate");
    assert_eq!(rotated.host, "legacy.sweet.tv");
    assert_eq!(rotated.stream_url, "https://legacy.sweet.tv/legacy/index.m3u8");
}

#[test]
fn sweet_player_controller_commands_pip_drm_and_live_edge_auto_reset() {
    let base_ms: i64 = 1_700_000_000_000;
    let plane = Arc::new(HeadlessPlaneBackend::new());
    let ctrl = DvrPlayerController::new(MpvConfig::headless(), plane.clone(), base_ms)
        .expect("create controller");

    ctrl.register_channels(vec![ChannelSummary {
        id: "ch_stb".to_owned(),
        number: 1,
        title: "STB HD".to_owned(),
        logo_uri: "cache://logo/ch_stb.webp".to_owned(),
        archive_hours: 168,
        categories: None,
        favourite: None,
    }]);
    ctrl.register_epg(vec![
        EpgProgram {
            id: "epg_prev".to_owned(),
            channel_id: "ch_stb".to_owned(),
            title: "Prev Show".to_owned(),
            subtitle: None,
            start_ms: base_ms - 200_000,
            end_ms: base_ms - 50_000,
            poster_uri: None,
            can_archive: Some(true),
        },
        EpgProgram {
            id: "epg_now".to_owned(),
            channel_id: "ch_stb".to_owned(),
            title: "Now Show".to_owned(),
            subtitle: None,
            start_ms: base_ms - 50_000,
            end_ms: base_ms + 100_000,
            poster_uri: None,
            can_archive: Some(true),
        },
    ]);

    // Unknown channel returns StreamUnavailable without advancing lastAckTxId
    let err = ctrl
        .execute_command(
            &ClientCommand::PlayChannel {
                tx_id: 99,
                channel_id: "ch_missing".to_owned(),
                start_timestamp_ms: None,
            },
            base_ms + 100,
        )
        .unwrap_err();
    assert_eq!(err.code, CommandErrorCode::StreamUnavailable);
    assert_eq!(ctrl.snapshot().last_ack_tx_id, 0);

    // Play archive at base_ms - 100_000 (live edge base_ms + 1_000)
    let snap = ctrl
        .execute_command(
            &ClientCommand::PlayChannel {
                tx_id: 1,
                channel_id: "ch_stb".to_owned(),
                start_timestamp_ms: Some(base_ms - 100_000),
            },
            base_ms + 1_000,
        )
        .unwrap();
    assert_eq!(snap.last_ack_tx_id, 1);
    assert_eq!(snap.mode, PlaybackMode::Archive);
    assert_eq!(snap.abr_cap, Some(AbrCap::P1080));
    assert_eq!(ctrl.plane_state(), PlaneMode::Fullscreen);
    assert!(ctrl.single_decoder_poster_only());

    // Enter PiP 480x270 bottom-right -> single_decoder_poster_only stays true
    let pip_mode = ctrl.set_pip_mode(true, None).unwrap();
    assert_eq!(pip_mode, PlaneMode::Pip(PipGeometry::DEFAULT_1080P));
    assert!(ctrl.single_decoder_poster_only());

    // Set speed 2.0 -> AbrCap::P720 and mpv high-speed offload active
    let snap_2x = ctrl
        .execute_command(
            &ClientCommand::SetSpeed {
                tx_id: 2,
                speed: PlaybackSpeed::X2,
            },
            base_ms + 2_000,
        )
        .unwrap();
    assert_eq!(snap_2x.last_ack_tx_id, 2);
    assert_eq!(snap_2x.speed, 2.0);
    assert_eq!(snap_2x.abr_cap, Some(AbrCap::P720));
    assert_eq!(ctrl.mpv_abr_cap(), AbrCap::P720);
    assert!(ctrl.mpv_high_speed_offload());
    assert!((ctrl.mpv_speed() - 2.0).abs() < 1e-6);

    // Out-of-window seek must fail with OutOfWindow and NOT advance lastAckTxId
    let oow = ctrl
        .execute_command(
            &ClientCommand::SeekTo {
                tx_id: 10,
                target_ms: 10,
            },
            base_ms + 2_500,
        )
        .unwrap_err();
    assert_eq!(oow.code, CommandErrorCode::OutOfWindow);
    assert_eq!(ctrl.snapshot().last_ack_tx_id, 2);

    // Live-edge auto-reset: Archive catches up within 1500ms of live edge -> Live @ speed 1.0, AbrCap::P1080
    let tick = ctrl.tick(base_ms + 5_000, 5_000, Some(base_ms + 4_000), false);
    assert!(tick.transitioned_to_live);
    assert_eq!(tick.snapshot.mode, PlaybackMode::Live);
    assert_eq!(tick.snapshot.speed, 1.0);
    assert_eq!(tick.snapshot.abr_cap, Some(AbrCap::P1080));
    assert!((ctrl.mpv_speed() - 1.0).abs() < 1e-6);
    assert!(!ctrl.mpv_high_speed_offload());

    // StepProgram Prev -> jumps back to archive program epg_prev
    let stepped = ctrl
        .execute_command(
            &ClientCommand::StepProgram {
                tx_id: 3,
                direction: StepDirection::Prev,
            },
            base_ms + 6_000,
        )
        .unwrap();
    assert_eq!(stepped.last_ack_tx_id, 3);
    assert_eq!(stepped.mode, PlaybackMode::Archive);
    assert_eq!(stepped.program_id.as_deref(), Some("epg_prev"));

    // D-pad seek coalescer integration through tick()
    assert_eq!(ctrl.push_dpad_seek(SeekDirection::Right, 10_000), 60);
    assert_eq!(ctrl.push_dpad_seek(SeekDirection::Right, 10_200), 240);
    let before_flush = ctrl.tick(base_ms + 6_500, 10_799, None, false);
    assert_eq!(before_flush.coalesced_seek_delta_sec, None);
    let after_flush = ctrl.tick(base_ms + 6_800, 10_800, None, false);
    assert_eq!(after_flush.coalesced_seek_delta_sec, Some(240));

    // Pause via PlayerController::set_paused
    let paused = ctrl.set_paused(true, base_ms + 7_000).unwrap();
    assert!(paused.paused);

    // Attach ClearKey DRM & decrypt via controller
    let drm_key = [0x42u8; 16];
    let drm_iv = [0x24u8; 16];
    ctrl.attach_test_drm(&drm_key, &drm_iv).unwrap();
    let sample = b"DRM protected segment";
    let cipher = ctrl.decrypt_drm_buffer(sample).unwrap();
    assert_eq!(ctrl.decrypt_drm_buffer(&cipher).unwrap(), sample);

    // PlayContent VOD
    let vod = ctrl
        .execute_command(
            &ClientCommand::PlayContent {
                tx_id: 4,
                source: ContentSource::Vod,
                content_id: "movie_1".to_owned(),
                episode_id: None,
                start_offset_ms: Some(12_000),
            },
            base_ms + 8_000,
        )
        .unwrap();
    assert_eq!(vod.mode, PlaybackMode::Vod);
    assert_eq!(vod.position_ms, 12_000);
    assert_eq!(vod.last_ack_tx_id, 4);

    // SetVolume & SetSystemPref
    let vol = ctrl
        .execute_command(
            &ClientCommand::SetVolume {
                tx_id: 5,
                volume: Some(65.0),
                delta: None,
                muted: Some(true),
            },
            base_ms + 8_500,
        )
        .unwrap();
    assert_eq!(vol.volume, Some(65));
    assert_eq!(vol.muted, Some(true));
    assert_eq!(vol.last_ack_tx_id, 5);

    let pref = ctrl
        .execute_command(
            &ClientCommand::SetSystemPref {
                tx_id: 6,
                lang: None,
                audio_out: None,
                quality_cap: Some(AbrCap::Unlimited),
                active_yt_profile_id: None,
            },
            base_ms + 8_800,
        )
        .unwrap();
    assert_eq!(pref.abr_cap, Some(AbrCap::Unlimited));
    assert_eq!(pref.last_ack_tx_id, 6);

    // StopPlayback hides plane -> single_decoder_poster_only == false
    let stopped = ctrl
        .execute_command(&ClientCommand::StopPlayback { tx_id: 7 }, base_ms + 9_000)
        .unwrap();
    assert_eq!(stopped.mode, PlaybackMode::Idle);
    assert_eq!(stopped.last_ack_tx_id, 7);
    assert_eq!(ctrl.plane_state(), PlaneMode::Hidden);
    assert!(!ctrl.single_decoder_poster_only());

    // Pure live-edge helper check when position_ms >= live_edge_ms
    let over = evaluate_live_edge_reset(
        PlaybackMode::Archive,
        false,
        2.0,
        1_010_500,
        1_010_000,
        AbrCap::P720,
        AbrCap::Unlimited,
    );
    assert!(over.transitioned_to_live);
    assert_eq!(over.mode, PlaybackMode::Live);
    assert_eq!(over.speed, 1.0);
    assert_eq!(over.abr_cap, AbrCap::Unlimited);
}

#[test]
fn session_switch_clears_stale_mpv_seek_position() {
    let base_ms: i64 = 1_700_000_000_000;
    let ctrl = DvrPlayerController::new_headless(base_ms).expect("create headless controller");

    // 1. Start TV channel and seek to an archive offset (sets mpv last_seek_ms)
    ctrl.execute_command(
        &ClientCommand::PlayChannel {
            tx_id: 1,
            channel_id: "ch_1".to_owned(),
            start_timestamp_ms: None,
        },
        base_ms,
    )
    .unwrap();
    let arch_target = base_ms - 120_000;
    let sought = ctrl
        .execute_command(
            &ClientCommand::SeekTo {
                tx_id: 2,
                target_ms: arch_target,
            },
            base_ms + 500,
        )
        .unwrap();
    assert_eq!(sought.position_ms, arch_target);

    // 2. Switch directly to VOD at start_offset_ms = 12_000; tick(None) must NOT revert to arch_target
    let vod = ctrl
        .execute_command(
            &ClientCommand::PlayContent {
                tx_id: 3,
                source: ContentSource::Vod,
                content_id: "vod_1".to_owned(),
                episode_id: None,
                start_offset_ms: Some(12_000),
            },
            base_ms + 1_000,
        )
        .unwrap();
    assert_eq!(vod.position_ms, 12_000);
    let after_vod_tick = ctrl.tick(base_ms + 1_500, 1_500, None, false);
    assert_eq!(after_vod_tick.snapshot.position_ms, 12_000);

    // 3. Seek inside VOD to 45_000, then switch to another channel archive at base_ms - 60_000
    ctrl.execute_command(
        &ClientCommand::SeekTo {
            tx_id: 4,
            target_ms: 45_000,
        },
        base_ms + 2_000,
    )
    .unwrap();
    let ch2_target = base_ms - 60_000;
    let ch2 = ctrl
        .execute_command(
            &ClientCommand::PlayChannel {
                tx_id: 5,
                channel_id: "ch_2".to_owned(),
                start_timestamp_ms: Some(ch2_target),
            },
            base_ms + 2_500,
        )
        .unwrap();
    assert_eq!(ch2.position_ms, ch2_target);
    let after_ch2_tick = ctrl.tick(base_ms + 3_000, 3_000, None, false);
    assert_eq!(after_ch2_tick.snapshot.position_ms, ch2_target);
}

#[test]
fn play_content_rejects_all_unreleased_series_when_episode_id_is_none() {
    let base_ms: i64 = 1_700_000_000_000;
    let ctrl = DvrPlayerController::new_headless(base_ms).expect("create headless controller");

    ctrl.register_content(VodCatalogItem {
        id: "series_unreleased".to_owned(),
        kind: VodKind::Series,
        title: "Upcoming Series".to_owned(),
        subtitle: None,
        description: None,
        poster_uri: "cache://poster/upcoming".to_owned(),
        banner_uri: None,
        duration_ms: Some(3_600_000),
        year: Some(2026),
        imdb: None,
        channel_title: None,
        published_ms: None,
        view_count: None,
        is_live: None,
        episode_count: Some(2),
        favourite: None,
        seasons: Some(vec![VodSeason {
            number: 1,
            title: "Season 1".to_owned(),
            episodes: vec![
                VodEpisode {
                    id: "ep_soon".to_owned(),
                    number: 1,
                    title: "Episode 1".to_owned(),
                    duration_ms: 2_700_000,
                    poster_uri: None,
                    coming_soon: Some(true),
                },
                VodEpisode {
                    id: "ep_zero".to_owned(),
                    number: 2,
                    title: "Episode 2".to_owned(),
                    duration_ms: 0,
                    poster_uri: None,
                    coming_soon: None,
                },
            ],
        }]),
        channel_id: None,
        start_ms: None,
    });

    let err = ctrl
        .execute_command(
            &ClientCommand::PlayContent {
                tx_id: 1,
                source: ContentSource::Vod,
                content_id: "series_unreleased".to_owned(),
                episode_id: None,
                start_offset_ms: None,
            },
            base_ms + 100,
        )
        .unwrap_err();
    assert_eq!(err.code, CommandErrorCode::StreamUnavailable);
    assert_eq!(ctrl.snapshot().last_ack_tx_id, 0);

    // Series with at least one released episode auto-selects the released episode
    ctrl.register_content(VodCatalogItem {
        id: "series_mixed".to_owned(),
        kind: VodKind::Series,
        title: "Mixed Series".to_owned(),
        subtitle: None,
        description: None,
        poster_uri: "cache://poster/mixed".to_owned(),
        banner_uri: None,
        duration_ms: None,
        year: Some(2026),
        imdb: None,
        channel_title: None,
        published_ms: None,
        view_count: None,
        is_live: None,
        episode_count: Some(2),
        favourite: None,
        seasons: Some(vec![VodSeason {
            number: 1,
            title: "Season 1".to_owned(),
            episodes: vec![
                VodEpisode {
                    id: "ep_unrel".to_owned(),
                    number: 1,
                    title: "Unreleased".to_owned(),
                    duration_ms: 0,
                    poster_uri: None,
                    coming_soon: None,
                },
                VodEpisode {
                    id: "ep_rel".to_owned(),
                    number: 2,
                    title: "Released".to_owned(),
                    duration_ms: 2_400_000,
                    poster_uri: None,
                    coming_soon: Some(false),
                },
            ],
        }]),
        channel_id: None,
        start_ms: None,
    });

    let ok = ctrl
        .execute_command(
            &ClientCommand::PlayContent {
                tx_id: 2,
                source: ContentSource::Vod,
                content_id: "series_mixed".to_owned(),
                episode_id: None,
                start_offset_ms: None,
            },
            base_ms + 200,
        )
        .unwrap();
    assert_eq!(ok.episode_id.as_deref(), Some("ep_rel"));
    assert_eq!(ok.window.max_seek_ms, 2_400_000);
    assert_eq!(ok.last_ack_tx_id, 2);
}

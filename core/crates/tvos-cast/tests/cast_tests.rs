use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use tvos_cast::{
    AirplayMode, AirplayReceiver, AirplayRelay, AirplayState, CastBridge, CastBridgeError,
    CastManagerConfig, CastReceiverKind, CastReceiverManager, MiceCommand, MiceFramer,
    MiracastReceiver, MoonlightReceiver, RtpReorderBuffer, RtspSink, build_edid_1080p60,
    build_wsc_vendor_extension, format_edid_wfd,
};
use tvos_protocol::CastOwner;

const SPS_IPHONE: &[u8] = b"\x00\x00\x00\x01\x67\x64\x00\x1f";
const SPS_MAC: &[u8] = b"\x00\x00\x00\x01\x27\x64\x00\x2a";
const PPS: &[u8] = b"\x00\x00\x00\x01\x68\xee\x3c\x80";
const IDR: &[u8] = b"\x00\x00\x00\x01\x65\x88\x88\x88\x88";
const P_SLICE: &[u8] = b"\x00\x00\x00\x01\x41\x9a\x9a\x9a";

#[test]
fn airplay_sps_relay_anchors_splits_and_enforces_8mib_cap() {
    let mut relay = AirplayRelay::new();
    relay.feed(P_SLICE).unwrap();
    assert!(relay.kept_bytes().is_none());

    let mut frame = Vec::new();
    frame.extend_from_slice(SPS_IPHONE);
    frame.extend_from_slice(PPS);
    frame.extend_from_slice(IDR);
    frame.extend_from_slice(P_SLICE);
    relay.feed(&frame).unwrap();
    assert_eq!(relay.kept_bytes().unwrap(), frame);

    // Split 0x27 Mac SPS start code across two reads
    let mut mac_stream = Vec::new();
    mac_stream.extend_from_slice(P_SLICE);
    mac_stream.extend_from_slice(SPS_MAC);
    mac_stream.extend_from_slice(PPS);
    mac_stream.extend_from_slice(IDR);
    let cut = P_SLICE.len() + 3;
    relay.feed(&mac_stream[..cut]).unwrap();
    relay.feed(&mac_stream[cut..]).unwrap();

    let mut expected_mac = Vec::new();
    expected_mac.extend_from_slice(SPS_MAC);
    expected_mac.extend_from_slice(PPS);
    expected_mac.extend_from_slice(IDR);
    assert_eq!(relay.kept_bytes().unwrap(), expected_mac);

    // Exceeding 8 MiB KEEP_MAX clears kept bytes until next SPS
    let big_p = vec![0x11u8; AirplayRelay::KEEP_MAX + 1];
    relay.feed(&big_p).unwrap();
    assert!(relay.kept_bytes().is_none());
    assert_eq!(relay.overflow_drops(), 1);

    relay.feed(P_SLICE).unwrap();
    assert!(relay.kept_bytes().is_none());

    relay.feed(SPS_IPHONE).unwrap();
    assert_eq!(relay.kept_bytes().unwrap(), SPS_IPHONE);

    relay.reset();
    assert!(relay.kept_bytes().is_none());
}

#[test]
fn airplay_raop_playfair_pin_and_audio_vs_mirroring_modes() {
    // 1. Audio-only AirPlay with 4-digit PIN
    let mut audio_rx = AirplayReceiver::new(42, true);
    let pin = audio_rx.pin();
    assert_eq!(pin.len(), 4);
    assert!(pin.chars().all(|c| c.is_ascii_digit()));

    let opt = audio_rx
        .feed_rtsp(b"OPTIONS * RTSP/1.0\r\nCSeq: 1\r\n\r\n")
        .unwrap()
        .unwrap();
    assert_eq!(opt.state, AirplayState::Options);
    assert!(String::from_utf8_lossy(&opt.response).contains("200 OK"));

    // Wrong PIN -> 403
    let bad_pair = audio_rx
        .feed_rtsp(b"POST /pair-setup RTSP/1.0\r\nCSeq: 2\r\nContent-Length: 4\r\n\r\n9999")
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&bad_pair.response).contains("403 Forbidden"));
    assert!(!audio_rx.is_pin_verified());

    // Correct PIN -> 200
    let pair_req = format!(
        "POST /pair-setup RTSP/1.0\r\nCSeq: 3\r\nContent-Length: 4\r\n\r\n{pin}"
    );
    let ok_pair = audio_rx
        .feed_rtsp(pair_req.as_bytes())
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&ok_pair.response).contains("200 OK"));
    assert!(audio_rx.is_pin_verified());

    // PlayFair stage 1 (16 bytes) and stage 2 (164 bytes)
    let mut fp1 = vec![0u8; 16];
    fp1[..4].copy_from_slice(b"FPLY");
    fp1[4] = 0x03;
    fp1[6] = 0x01;
    let fp1_req = [
        b"POST /fp-setup RTSP/1.0\r\nCSeq: 4\r\nContent-Length: 16\r\n\r\n".as_slice(),
        &fp1,
    ]
    .concat();
    let fp1_out = audio_rx.feed_rtsp(&fp1_req).unwrap().unwrap();
    assert_eq!(fp1_out.state, AirplayState::FpSetup1);
    assert_eq!(audio_rx.fairplay_stage(), 1);

    let mut fp2 = vec![0u8; 164];
    fp2[..4].copy_from_slice(b"FPLY");
    fp2[4] = 0x03;
    fp2[6] = 0x03;
    let fp2_req = [
        b"POST /fp-setup RTSP/1.0\r\nCSeq: 5\r\nContent-Length: 164\r\n\r\n".as_slice(),
        &fp2,
    ]
    .concat();
    let fp2_out = audio_rx.feed_rtsp(&fp2_req).unwrap().unwrap();
    assert_eq!(fp2_out.state, AirplayState::FpSetup2);
    assert_eq!(audio_rx.fairplay_stage(), 2);

    let announce = b"ANNOUNCE rtsp://127.0.0.1/1 RTSP/1.0\r\nCSeq: 6\r\nContent-Length: 20\r\n\r\nm=audio 0 RTP/AVP 96";
    let ann_out = audio_rx.feed_rtsp(announce).unwrap().unwrap();
    assert_eq!(ann_out.mode, AirplayMode::AudioOnly);

    let setup = b"SETUP rtsp://127.0.0.1/1 RTSP/1.0\r\nCSeq: 7\r\nTransport: RTP/AVP/UDP;unicast;mode=record\r\n\r\n";
    let setup_out = audio_rx.feed_rtsp(setup).unwrap().unwrap();
    assert!(setup_out.should_pause_playback);
    assert!(!setup_out.should_take_display_handoff);

    // 2. Mirroring mode
    let mut mirror_rx = AirplayReceiver::new(1, false);
    let mirror_setup = b"SETUP rtsp://127.0.0.1/2 RTSP/1.0\r\nCSeq: 1\r\nTransport: RTP/AVP/TCP;unicast;mode=record;video=110\r\n\r\n";
    let mirror_out = mirror_rx.feed_rtsp(mirror_setup).unwrap().unwrap();
    assert_eq!(mirror_out.mode, AirplayMode::Mirroring);
    assert!(mirror_out.should_take_display_handoff);
    assert!(!mirror_out.should_pause_playback);
}

fn mice_tlv(t: u8, v: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(3 + v.len());
    out.push(t);
    out.extend_from_slice(&(v.len() as u16).to_be_bytes());
    out.extend_from_slice(v);
    out
}

fn mice_msg(cmd: u8, tlvs: &[u8]) -> Vec<u8> {
    let total = (4 + tlvs.len()) as u16;
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(&total.to_be_bytes());
    out.push(1);
    out.push(cmd);
    out.extend_from_slice(tlvs);
    out
}

#[test]
fn miracast_mice_tlv_wsc_extension_and_edid_checksum() {
    let utf16_name: Vec<u8> = "TEST-PC"
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let mut tlvs = Vec::new();
    tlvs.extend_from_slice(&mice_tlv(0, &utf16_name));
    tlvs.extend_from_slice(&mice_tlv(2, &7255u16.to_be_bytes()));
    let src_id: Vec<u8> = (0u8..16u8).collect();
    tlvs.extend_from_slice(&mice_tlv(3, &src_id));

    let combined = [mice_msg(1, &tlvs), mice_msg(2, &[])].concat();
    let mut framer = MiceFramer::new();
    let mut parsed = Vec::new();
    for b in combined.chunks(1) {
        parsed.extend(framer.feed(b).unwrap());
    }
    assert_eq!(parsed.len(), 2);
    match &parsed[0] {
        MiceCommand::SourceReady(sr) => {
            assert_eq!(sr.friendly_name, "TEST-PC");
            assert_eq!(sr.rtsp_port, 7255);
            assert_eq!(sr.source_id.unwrap(), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
        }
        other => panic!("expected SourceReady, got {other:?}"),
    }
    assert_eq!(parsed[1], MiceCommand::StopProjection);

    // Invalid MICE size < 4 returns error
    assert!(framer.feed(&[0x00, 0x02, 0x01, 0x01]).is_err());

    // WSC vendor extension 00 01 37
    let ext = build_wsc_vendor_extension("mediastick", "192.168.1.14").unwrap();
    let want = [
        [0x00u8, 0x01, 0x37].as_slice(),
        &[0x20, 0x01, 0x00, 0x01, 0x05],
        &[0x20, 0x02, 0x00, 0x0a],
        b"mediastick",
        &[0x20, 0x05, 0x00, 0x0c],
        b"192.168.1.14",
    ]
    .concat();
    assert_eq!(ext, want);

    // 128-byte EDID 1.3 1080p60 + checksum
    let edid = build_edid_1080p60();
    assert_eq!(edid.len(), 128);
    let checksum_sum: u32 = edid.iter().map(|&b| b as u32).sum();
    assert_eq!(checksum_sum % 256, 0);
    assert_eq!(&edid[0..8], &[0, 255, 255, 255, 255, 255, 255, 0]);
    let d = &edid[54..72];
    let clock = (d[0] as u32) | ((d[1] as u32) << 8);
    let h = (d[2] as u32) | (((d[4] >> 4) as u32) << 8);
    let v = (d[5] as u32) | (((d[7] >> 4) as u32) << 8);
    assert_eq!((clock, h, v), (14850, 1920, 1080));
    let wfd_edid = format_edid_wfd(&edid).unwrap();
    assert!(wfd_edid.starts_with("0001 "));
    assert_eq!(wfd_edid.len(), 5 + 256);
}

#[test]
fn miracast_rtsp_sink_m1_to_m7_and_rtp_reorder_idr_trigger() {
    let mut sink = RtspSink::new(19000);

    // M1 OPTIONS
    sink.feed(b"OPTIONS * RTSP/1.0\r\nCSeq: 1\r\nRequire: org.wfa.wfd1.0\r\n\r\n")
        .unwrap();
    let out1 = sink.drain_outgoing();
    assert_eq!(out1.len(), 2);
    assert!(String::from_utf8_lossy(&out1[0]).contains("200 OK"));
    assert!(String::from_utf8_lossy(&out1[1]).starts_with("OPTIONS * RTSP/1.0"));

    // M3 GET_PARAMETER
    let m3_body = "wfd_video_formats\r\nwfd_client_rtp_ports\r\nmicrosoft_max_bitrate\r\nwfd_idr_request_capability\r\n";
    let m3_req = format!(
        "GET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 2\r\nContent-Length: {}\r\n\r\n{}",
        m3_body.len(),
        m3_body
    );
    sink.feed(m3_req.as_bytes()).unwrap();
    let m3_resp = String::from_utf8_lossy(&sink.drain_outgoing()[0]).into_owned();
    assert!(m3_resp.contains("wfd_video_formats: 40 00 01 10 000001eb"));
    assert!(m3_resp.contains("microsoft_max_bitrate: 20000000"));
    assert!(m3_resp.contains("wfd_idr_request_capability: 1"));

    // M4 + M5 trigger SETUP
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
    sink.feed(m4_req.as_bytes()).unwrap();
    let out45 = sink.drain_outgoing();
    assert_eq!(out45.len(), 2);
    assert!(String::from_utf8_lossy(&out45[1]).starts_with("SETUP rtsp://192.168.1.50/wfd1.0/streamid=0"));

    // M6 SETUP 200 OK -> before_play + sends M7 PLAY
    sink.feed(b"RTSP/1.0 200 OK\r\nCSeq: 2\r\nSession: 7F3A9C21;timeout=30\r\n\r\n")
        .unwrap();
    assert_eq!(sink.before_play_count(), 1);
    assert_eq!(sink.session_id(), "7F3A9C21");
    assert_eq!(sink.timeout_secs(), 30);
    let out6 = sink.drain_outgoing();
    assert!(String::from_utf8_lossy(&out6[0]).starts_with("PLAY rtsp://192.168.1.50/wfd1.0/streamid=0"));

    // M7 PLAY 200 OK -> playing
    sink.feed(b"RTSP/1.0 200 OK\r\nCSeq: 3\r\n\r\n").unwrap();
    assert!(sink.is_playing());
    assert_eq!(sink.playing_count(), 1);

    // RTP REORDER = 3 + loss -> IDR trigger
    let mut rx = MiracastReceiver::new(19000);
    let make_rtp = |seq: u16, tag: u8| {
        let mut pkt = vec![0x80, 33];
        pkt.extend_from_slice(&seq.to_be_bytes());
        pkt.extend_from_slice(&[0u8; 8]);
        pkt.push(0x47);
        pkt.push(tag);
        pkt
    };
    assert_eq!(rx.feed_rtp_and_check_idr(&make_rtp(65534, 1)).unwrap().lost, 0);
    assert_eq!(rx.feed_rtp_and_check_idr(&make_rtp(65535, 2)).unwrap().lost, 0);
    // Out-of-order within REORDER=3 (0 missing, 1 and 2 arrive first, then 0 arrives)
    assert!(rx.feed_rtp_and_check_idr(&make_rtp(1, 4)).unwrap().payloads.is_empty());
    let late0 = rx.feed_rtp_and_check_idr(&make_rtp(0, 3)).unwrap();
    assert_eq!(late0.lost, 0);
    assert_eq!(late0.payloads, vec![vec![0x47, 3], vec![0x47, 4]]);
    assert_eq!(rx.rtsp.idr_count(), 0);

    // Gap > REORDER=3 (skip seq 2, push 3, 4, 5, 6) triggers IDR request
    let mut total_lost = 0;
    for s in 3u16..=6u16 {
        let res = rx.feed_rtp_and_check_idr(&make_rtp(s, s as u8)).unwrap();
        total_lost += res.lost;
    }
    assert_eq!(total_lost, 1);
    assert_eq!(rx.rtsp.idr_count(), 1);
    let idr_msg = String::from_utf8_lossy(&rx.rtsp.drain_outgoing()[0]).into_owned();
    assert!(idr_msg.contains("wfd_idr_request"));
}

#[test]
fn rtp_order_handles_duplicates_and_large_jumps() {
    let mut order = RtpReorderBuffer::new();
    assert_eq!(order.push(10, b"a").payloads, vec![b"a".to_vec()]);
    assert!(order.push(10, b"dup").payloads.is_empty());
    assert!(order.push(9, b"past").payloads.is_empty());
    let jump = order.push(30_000, b"new");
    assert!(jump.lost > 0);
    assert_eq!(jump.payloads, vec![b"new".to_vec()]);
}

fn build_moonlight_rtp(seq: u16, frame_idx: u32, flags: u8, marker: bool, payload: &[u8]) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(28 + payload.len());
    pkt.push(0x80);
    pkt.push(if marker { 0x80 | 96 } else { 96 });
    pkt.extend_from_slice(&seq.to_be_bytes());
    pkt.extend_from_slice(&[0u8; 8]);
    // NV_VIDEO_PACKET (16 bytes LE)
    pkt.extend_from_slice(&(seq as u32).to_le_bytes()); // streamPacketIndex
    pkt.extend_from_slice(&frame_idx.to_le_bytes());
    pkt.push(flags);
    pkt.push(0); // reserved
    pkt.push(0); // multiFecFlags
    pkt.push(0); // multiFecBlocks
    pkt.extend_from_slice(&0u32.to_le_bytes()); // fecInfo
    pkt.extend_from_slice(payload);
    pkt
}

#[test]
fn moonlight_zero_reorder_slice_assembly_fec_recovery_and_idr_callback() {
    let mut ml = MoonlightReceiver::new();
    assert!(ml.is_zero_reorder());

    // Multi-packet IDR frame (SOF + EOF)
    let p1 = build_moonlight_rtp(1, 10, 0x04 | 0x01, false, &[0x00, 0x00, 0x00, 0x01, 0x67, 0x64]);
    let p2 = build_moonlight_rtp(2, 10, 0x02 | 0x01, true, &[0x00, 0x00, 0x00, 0x01, 0x65, 0x88]);
    ml.feed_rtp(&p1).unwrap();
    assert!(ml.drain_frames().is_empty());
    ml.feed_rtp(&p2).unwrap();
    let frames = ml.drain_frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].frame_index, 10);
    assert!(frames[0].is_idr);
    assert_eq!(
        frames[0].annexb_data,
        vec![0x00, 0x00, 0x00, 0x01, 0x67, 0x64, 0x00, 0x00, 0x00, 0x01, 0x65, 0x88]
    );

    // Late packet from frame 9 is immediately dropped without stalling (zero-reorder)
    let stale = build_moonlight_rtp(3, 9, 0x02 | 0x01, true, &[0x41, 0x9a]);
    ml.feed_rtp(&stale).unwrap();
    assert!(ml.drain_frames().is_empty());

    // FEC XOR parity recovery: 2 data shards + 1 XOR parity shard; shard 1 is dropped!
    let s0 = [0x00u8, 0x00, 0x00, 0x01, 0x41, 0x10];
    let s1 = [0x22u8, 0x33, 0x44, 0x55, 0x66, 0x77];
    let parity: Vec<u8> = s0.iter().zip(s1.iter()).map(|(a, b)| a ^ b).collect();

    assert!(!ml.feed_fec_shard(11, 0, 0, 2, 1, &s0, false).unwrap());
    let recovered = ml.feed_fec_shard(11, 0, 2, 2, 1, &parity, true).unwrap();
    assert!(recovered);
    assert_eq!(ml.stats().fec_recovered_shards, 1);

    let fec_frames = ml.drain_frames();
    assert_eq!(fec_frames.len(), 1);
    assert_eq!(fec_frames[0].frame_index, 11);
    assert_eq!(fec_frames[0].annexb_data, [s0.as_slice(), s1.as_slice()].concat());

    // Unrecoverable loss triggers IDR request callback
    let bad_p = build_moonlight_rtp(10, 12, 0x04 | 0x01, false, &[0x41, 0x01]);
    let next_p = build_moonlight_rtp(12, 13, 0x04 | 0x01, false, &[0x41, 0x02]);
    ml.feed_rtp(&bad_p).unwrap();
    ml.feed_rtp(&next_p).unwrap();
    let idrs = ml.drain_idr_requests();
    assert!(!idrs.is_empty());
}

#[test]
fn cast_receiver_manager_enforces_mutual_exclusion_and_audio_vs_mirroring() {
    let mgr = CastReceiverManager::new(CastManagerConfig {
        airplay_pin_required: true,
        airplay_pin_seed: 777,
        miracast_rtp_port: 19000,
        default_device_name: "Living Room Stick".into(),
    });

    let nal_count = Arc::new(AtomicUsize::new(0));
    let nal_count_cb = Arc::clone(&nal_count);
    mgr.set_nal_frame_callback(Arc::new(move |bytes, kind| {
        if !bytes.is_empty() && kind == CastReceiverKind::Airplay {
            nal_count_cb.fetch_add(1, Ordering::SeqCst);
        }
    }));

    let pause_count = Arc::new(AtomicUsize::new(0));
    let pause_count_cb = Arc::clone(&pause_count);
    mgr.set_audio_pause_callback(Arc::new(move || {
        pause_count_cb.fetch_add(1, Ordering::SeqCst);
    }));

    // Audio-only AirPlay pauses playback without taking display ownership
    let pin = mgr.airplay_pin().unwrap();
    let pair = format!("POST /pair-setup RTSP/1.0\r\nCSeq: 1\r\nContent-Length: 4\r\n\r\n{pin}");
    mgr.feed_airplay_rtsp(pair.as_bytes()).unwrap();
    mgr.feed_airplay_rtsp(
        b"SETUP rtsp://127.0.0.1/1 RTSP/1.0\r\nCSeq: 2\r\nTransport: RTP/AVP/UDP;unicast;mode=record\r\n\r\n",
    )
    .unwrap();
    assert_eq!(pause_count.load(Ordering::SeqCst), 1);
    assert_eq!(mgr.cast_state().owner, CastOwner::Shell);

    // Start AirPlay display receiver -> Miracast and Moonlight are rejected with Busy
    let snap = mgr.start_receiver(CastReceiverKind::Airplay).unwrap();
    assert_eq!(snap.owner, CastOwner::Airplay);
    assert_eq!(snap.pin_code.as_deref(), Some(pin.as_str()));

    assert_eq!(
        mgr.start_receiver(CastReceiverKind::Miracast),
        Err(CastBridgeError::Busy {
            active: CastOwner::Airplay
        })
    );
    assert_eq!(
        mgr.start_receiver(CastReceiverKind::Moonlight),
        Err(CastBridgeError::Busy {
            active: CastOwner::Airplay
        })
    );

    // Feed AirPlay H.264 NAL
    mgr.feed_airplay_h264(SPS_IPHONE).unwrap();
    assert_eq!(nal_count.load(Ordering::SeqCst), 1);
    assert_eq!(mgr.airplay_kept_h264().unwrap(), SPS_IPHONE);

    // Stop AirPlay -> Shell, then Moonlight can start
    let back = mgr.stop_receiver(CastReceiverKind::Airplay).unwrap();
    assert_eq!(back.owner, CastOwner::Shell);
    assert_eq!(mgr.active_receiver(), None);

    let ml_snap = mgr.start_receiver(CastReceiverKind::Moonlight).unwrap();
    assert_eq!(ml_snap.device_name.as_deref(), Some("Moonlight"));
    assert_eq!(mgr.active_receiver(), Some(CastReceiverKind::Moonlight));

    assert_eq!(
        mgr.start_receiver(CastReceiverKind::Airplay),
        Err(CastBridgeError::Busy {
            active: CastOwner::Miracast
        })
    );

    mgr.stop_receiver(CastReceiverKind::Moonlight).unwrap();
    assert_eq!(mgr.cast_state().owner, CastOwner::Shell);
}

#[test]
fn rtsp_parsers_reject_oversized_and_negative_content_length() {
    let mut airplay = AirplayReceiver::new(1, false);
    for bad_len in [
        "9999999999999999999",
        "18446744073709551615",
        "-1",
        "2000000",
        "12abc",
    ] {
        let req = format!(
            "POST /fp-setup RTSP/1.0\r\nCSeq: 1\r\nContent-Length: {bad_len}\r\n\r\nbody"
        );
        assert!(
            airplay.feed_rtsp(req.as_bytes()).is_err(),
            "airplay should reject Content-Length: {bad_len}"
        );
    }

    let mut sink = RtspSink::new(19000);
    for bad_len in [
        "9999999999999999999",
        "18446744073709551615",
        "-1",
        "2000000",
        "12abc",
    ] {
        let req = format!(
            "SET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 1\r\nContent-Length: {bad_len}\r\n\r\nbody"
        );
        assert!(
            sink.feed(req.as_bytes()).is_err(),
            "miracast RtspSink should reject Content-Length: {bad_len}"
        );
    }
}

fn run_miracast_m1_to_m7_session(mgr: &CastReceiverManager, session_id: &str) {
    // M1 OPTIONS -> expects 200 OK + M2 OPTIONS
    let out1 = mgr
        .feed_miracast_rtsp(b"OPTIONS * RTSP/1.0\r\nCSeq: 1\r\nRequire: org.wfa.wfd1.0\r\n\r\n")
        .unwrap();
    assert_eq!(out1.len(), 2);
    assert!(String::from_utf8_lossy(&out1[0]).contains("200 OK"));
    assert!(String::from_utf8_lossy(&out1[1]).starts_with("OPTIONS * RTSP/1.0"));

    // M3 GET_PARAMETER
    let m3_body = "wfd_video_formats\r\nwfd_client_rtp_ports\r\n";
    let m3_req = format!(
        "GET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 2\r\nContent-Length: {}\r\n\r\n{}",
        m3_body.len(),
        m3_body
    );
    let out3 = mgr.feed_miracast_rtsp(m3_req.as_bytes()).unwrap();
    assert!(String::from_utf8_lossy(&out3[0]).contains("wfd_video_formats: 40 00 01 10"));

    // M4 + M5 trigger SETUP (note CSeq of sink starts at 1 for M2, so SETUP is CSeq 2)
    let m4_m5 = "wfd_presentation_URL: rtsp://192.168.1.50/wfd1.0/streamid=0 none\r\nwfd_trigger_method: SETUP\r\n";
    let m4_req = format!(
        "SET_PARAMETER rtsp://localhost/wfd1.0 RTSP/1.0\r\nCSeq: 3\r\nContent-Length: {}\r\n\r\n{}",
        m4_m5.len(),
        m4_m5
    );
    let out45 = mgr.feed_miracast_rtsp(m4_req.as_bytes()).unwrap();
    assert_eq!(out45.len(), 2);
    assert!(String::from_utf8_lossy(&out45[1]).starts_with("SETUP rtsp://192.168.1.50/wfd1.0/streamid=0"));

    // M6 SETUP 200 OK -> sends M7 PLAY (CSeq 3)
    let setup_resp = format!(
        "RTSP/1.0 200 OK\r\nCSeq: 2\r\nSession: {session_id};timeout=30\r\n\r\n"
    );
    let out6 = mgr.feed_miracast_rtsp(setup_resp.as_bytes()).unwrap();
    assert_eq!(out6.len(), 1);
    assert!(String::from_utf8_lossy(&out6[0]).starts_with("PLAY rtsp://192.168.1.50/wfd1.0/streamid=0"));

    // M7 PLAY 200 OK -> playing
    mgr.feed_miracast_rtsp(b"RTSP/1.0 200 OK\r\nCSeq: 3\r\n\r\n")
        .unwrap();
    assert!(mgr.miracast_is_playing());
}

#[test]
fn miracast_teardown_and_second_full_m1_to_m7_session_works_cleanly() {
    let mgr = CastReceiverManager::default();

    // First session: start -> M1..M7 -> source TEARDOWN -> stop_receiver
    let s1 = mgr.start_receiver(CastReceiverKind::Miracast).unwrap();
    assert_eq!(s1.owner, CastOwner::Miracast);
    run_miracast_m1_to_m7_session(&mgr, "SESS1");
    mgr.feed_miracast_rtsp(b"TEARDOWN rtsp://192.168.1.50/wfd1.0/streamid=0 RTSP/1.0\r\nCSeq: 4\r\n\r\n")
        .unwrap();
    let back = mgr.stop_receiver(CastReceiverKind::Miracast).unwrap();
    assert_eq!(back.owner, CastOwner::Shell);
    assert!(!mgr.miracast_is_playing());

    // Second session: start -> full M1..M7 again must not stay wedged
    let s2 = mgr.start_receiver(CastReceiverKind::Miracast).unwrap();
    assert_eq!(s2.owner, CastOwner::Miracast);
    run_miracast_m1_to_m7_session(&mgr, "SESS2");
    mgr.stop_receiver(CastReceiverKind::Miracast).unwrap();
    assert_eq!(mgr.cast_state().owner, CastOwner::Shell);
}

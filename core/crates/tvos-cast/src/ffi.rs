#![allow(non_camel_case_types, dead_code)]

use std::os::raw::{c_char, c_int, c_void};

pub const TVOS_AIRPLAY_KEEP_MAX: usize = 8 * 1024 * 1024;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TvosAirplayState {
    Idle = 0,
    Options = 1,
    PairSetup = 2,
    PairVerify = 3,
    FpSetup1 = 4,
    FpSetup2 = 5,
    Announced = 6,
    Setup = 7,
    Recording = 8,
    Teardown = 9,
    Error = 10,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TvosAirplayMode {
    None = 0,
    AudioOnly = 1,
    Mirroring = 2,
}

#[repr(C)]
pub struct TvosAirplayRelay {
    pub kept: *mut u8,
    pub kept_len: usize,
    pub kept_cap: usize,
    pub tail: [u8; 3],
    pub tail_len: usize,
    pub total_fed_bytes: u64,
    pub sps_resets: u64,
    pub overflow_drops: u64,
}

#[repr(C)]
pub struct TvosAirplayRtspReq {
    pub method: [c_char; 32],
    pub uri: [c_char; 128],
    pub cseq: [c_char; 32],
    pub content_type: [c_char; 96],
    pub device_id: [c_char; 64],
    pub content_length: usize,
    pub valid: c_int,
}

#[repr(C)]
pub struct TvosAirplayRaop {
    pub state: TvosAirplayState,
    pub mode: TvosAirplayMode,
    pub pin: [c_char; 5],
    pub pin_required: c_int,
    pub pin_verified: c_int,
    pub fairplay_stage: c_int,
    pub fairplay_session_key: [u8; 16],
    pub device_name: [c_char; 64],
    pub audio_port: u16,
    pub video_port: u16,
    pub control_port: u16,
    pub timing_port: u16,
    pub session_id: u32,
    pub relay: TvosAirplayRelay,
}

pub const TVOS_MICE_SOURCE_READY: u8 = 1;
pub const TVOS_MICE_STOP_PROJECTION: u8 = 2;
pub const TVOS_MICE_DEFAULT_RTSP_PORT: u16 = 7236;
pub const TVOS_MIRACAST_MAX_BITRATE: u32 = 20_000_000;
pub const TVOS_MIRACAST_RTP_REORDER: usize = 3;

#[repr(C)]
pub struct TvosMiceSourceReady {
    pub friendly_name: [c_char; 256],
    pub rtsp_port: u16,
    pub source_id: [u8; 16],
    pub has_source_id: c_int,
}

#[repr(C)]
pub struct TvosMiceStream {
    pub buf: *mut u8,
    pub len: usize,
    pub cap: usize,
}

pub type TvosMiceMsgCb =
    Option<unsafe extern "C" fn(command: u8, tlv_bytes: *const u8, tlv_len: usize, user_data: *mut c_void)>;

pub type TvosWfdSendCb =
    Option<unsafe extern "C" fn(data: *const u8, len: usize, user_data: *mut c_void)>;
pub type TvosWfdEventCb = Option<unsafe extern "C" fn(user_data: *mut c_void) -> c_int>;

#[repr(C)]
pub struct TvosWfdRtspSink {
    pub rtp_port: u16,
    pub max_bitrate: u32,
    pub fps30: c_int,
    pub cseq: u32,
    pub sent_m2: c_int,
    pub playing: c_int,
    pub ended: c_int,
    pub end_reason: [c_char; 128],
    pub url: [c_char; 256],
    pub video_format: [c_char; 128],
    pub audio_codec: [c_char; 64],
    pub session: [c_char; 64],
    pub timeout_secs: u32,
    pub idr_count: u32,
    pub pending_methods: [[c_char; 24]; 16],
    pub pending_cseqs: [u32; 16],
    pub pending_count: usize,
    pub rx_buf: *mut u8,
    pub rx_len: usize,
    pub rx_cap: usize,
    pub send_cb: TvosWfdSendCb,
    pub before_play_cb: TvosWfdEventCb,
    pub on_playing_cb: TvosWfdEventCb,
    pub user_data: *mut c_void,
}

pub const TVOS_RTP_SLOT_CAP: usize = 8;
pub const TVOS_RTP_MAX_PAYLOAD: usize = 2048;

#[repr(C)]
pub struct TvosRtpSlot {
    pub occupied: c_int,
    pub seq: u16,
    pub data: [u8; TVOS_RTP_MAX_PAYLOAD],
    pub len: usize,
}

#[repr(C)]
pub struct TvosRtpOrder {
    pub has_expected: c_int,
    pub expected: u16,
    pub slots: [TvosRtpSlot; TVOS_RTP_SLOT_CAP],
    pub waiting_count: usize,
    pub packets_in: u64,
    pub packets_out: u64,
    pub lost_total: u64,
    pub idr_needed: c_int,
}

pub type TvosRtpEmitCb =
    Option<unsafe extern "C" fn(payload: *const u8, len: usize, user_data: *mut c_void)>;

pub const TVOS_ML_FLAG_CONTAINS_PIC_DATA: u8 = 0x01;
pub const TVOS_ML_FLAG_EOF: u8 = 0x02;
pub const TVOS_ML_FLAG_SOF: u8 = 0x04;
pub const TVOS_ML_MAX_DATA_SHARDS: usize = 32;
pub const TVOS_ML_MAX_FEC_SHARDS: usize = 8;
pub const TVOS_ML_MAX_SHARD_BYTES: usize = 1600;

pub type TvosMlFrameCb = Option<
    unsafe extern "C" fn(
        frame_index: u32,
        annexb_data: *const u8,
        len: usize,
        is_idr: c_int,
        user_data: *mut c_void,
    ),
>;

pub type TvosMlIdrCb = Option<
    unsafe extern "C" fn(frame_index: u32, reason: *const c_char, user_data: *mut c_void),
>;

#[repr(C)]
pub struct TvosMlFecBlock {
    pub frame_index: u32,
    pub block_index: u8,
    pub nr_data_shards: u16,
    pub nr_fec_shards: u16,
    pub shard_size: usize,
    pub data_present: [u8; TVOS_ML_MAX_DATA_SHARDS],
    pub fec_present: [u8; TVOS_ML_MAX_FEC_SHARDS],
    pub data_shards: [[u8; TVOS_ML_MAX_SHARD_BYTES]; TVOS_ML_MAX_DATA_SHARDS],
    pub data_lens: [usize; TVOS_ML_MAX_DATA_SHARDS],
    pub fec_shards: [[u8; TVOS_ML_MAX_SHARD_BYTES]; TVOS_ML_MAX_FEC_SHARDS],
    pub fec_lens: [usize; TVOS_ML_MAX_FEC_SHARDS],
    pub active: c_int,
    pub completed: c_int,
}

#[repr(C)]
pub struct TvosMoonlightCtx {
    pub zero_reorder: c_int,
    pub current_frame_index: u32,
    pub has_frame: c_int,
    pub frame_is_idr: c_int,
    pub frame_saw_sof: c_int,
    pub frame_buf: *mut u8,
    pub frame_len: usize,
    pub frame_cap: usize,
    pub last_rtp_seq: u16,
    pub has_rtp_seq: c_int,
    pub packets_received: u64,
    pub frames_assembled: u64,
    pub fec_recovered_shards: u64,
    pub unrecoverable_frames: u64,
    pub idr_requests: u64,
    pub fec: TvosMlFecBlock,
    pub frame_cb: TvosMlFrameCb,
    pub idr_cb: TvosMlIdrCb,
    pub user_data: *mut c_void,
}

unsafe extern "C" {
    pub fn tvos_airplay_relay_init(relay: *mut TvosAirplayRelay);
    pub fn tvos_airplay_relay_destroy(relay: *mut TvosAirplayRelay);
    pub fn tvos_airplay_relay_reset(relay: *mut TvosAirplayRelay);
    pub fn tvos_airplay_relay_feed(
        relay: *mut TvosAirplayRelay,
        data: *const u8,
        len: usize,
    ) -> c_int;
    pub fn tvos_airplay_relay_copy_kept(
        relay: *const TvosAirplayRelay,
        out_buf: *mut u8,
        out_cap: usize,
    ) -> usize;

    pub fn tvos_airplay_generate_pin(entropy: u32, out_pin: *mut c_char);
    pub fn tvos_airplay_raop_init(ctx: *mut TvosAirplayRaop, pin_seed: u32, pin_required: c_int);
    pub fn tvos_airplay_raop_destroy(ctx: *mut TvosAirplayRaop);
    pub fn tvos_airplay_raop_reset(ctx: *mut TvosAirplayRaop, pin_seed: u32, pin_required: c_int);
    pub fn tvos_airplay_verify_pin(ctx: *mut TvosAirplayRaop, pin: *const c_char) -> c_int;
    pub fn tvos_airplay_playfair_step(
        ctx: *mut TvosAirplayRaop,
        req_body: *const u8,
        req_len: usize,
        out_resp: *mut u8,
        out_cap: usize,
        out_resp_len: *mut usize,
    ) -> c_int;
    pub fn tvos_airplay_feed_rtsp(
        ctx: *mut TvosAirplayRaop,
        data: *const u8,
        len: usize,
        out_parsed: *mut TvosAirplayRtspReq,
        out_resp: *mut u8,
        out_resp_cap: usize,
        out_resp_len: *mut usize,
    ) -> c_int;

    pub fn tvos_mice_stream_init(s: *mut TvosMiceStream);
    pub fn tvos_mice_stream_destroy(s: *mut TvosMiceStream);
    pub fn tvos_mice_stream_reset(s: *mut TvosMiceStream);
    pub fn tvos_mice_stream_feed(
        s: *mut TvosMiceStream,
        data: *const u8,
        len: usize,
        cb: TvosMiceMsgCb,
        user_data: *mut c_void,
    ) -> c_int;
    pub fn tvos_mice_parse_source_ready(
        tlv_bytes: *const u8,
        tlv_len: usize,
        out_info: *mut TvosMiceSourceReady,
    );
    pub fn tvos_miracast_build_wsc_extension(
        hostname: *const c_char,
        ipv4: *const c_char,
        out_buf: *mut u8,
        out_cap: usize,
        out_len: *mut usize,
    ) -> c_int;
    pub fn tvos_miracast_build_edid_1080p60(out_edid: *mut u8);
    pub fn tvos_miracast_format_edid_wfd(
        edid: *const u8,
        edid_len: usize,
        out_str: *mut c_char,
        out_cap: usize,
    ) -> c_int;

    pub fn tvos_wfd_rtsp_sink_init(
        sink: *mut TvosWfdRtspSink,
        rtp_port: u16,
        send_cb: TvosWfdSendCb,
        before_play_cb: TvosWfdEventCb,
        on_playing_cb: TvosWfdEventCb,
        user_data: *mut c_void,
    );
    pub fn tvos_wfd_rtsp_sink_reset(sink: *mut TvosWfdRtspSink);
    pub fn tvos_wfd_rtsp_sink_destroy(sink: *mut TvosWfdRtspSink);
    pub fn tvos_wfd_rtsp_sink_feed(
        sink: *mut TvosWfdRtspSink,
        data: *const u8,
        len: usize,
    ) -> c_int;
    pub fn tvos_wfd_rtsp_sink_request_idr(sink: *mut TvosWfdRtspSink);
    pub fn tvos_wfd_rtsp_sink_teardown(sink: *mut TvosWfdRtspSink);

    pub fn tvos_miracast_parse_rtp(
        pkt: *const u8,
        pkt_len: usize,
        out_seq: *mut u16,
        out_payload_off: *mut usize,
        out_payload_len: *mut usize,
    ) -> c_int;
    pub fn tvos_miracast_rtp_order_init(order: *mut TvosRtpOrder);
    pub fn tvos_miracast_rtp_order_reset(order: *mut TvosRtpOrder);
    pub fn tvos_miracast_rtp_order_push(
        order: *mut TvosRtpOrder,
        seq: u16,
        payload: *const u8,
        payload_len: usize,
        emit_cb: TvosRtpEmitCb,
        user_data: *mut c_void,
    ) -> u32;

    pub fn tvos_moonlight_init(
        ctx: *mut TvosMoonlightCtx,
        frame_cb: TvosMlFrameCb,
        idr_cb: TvosMlIdrCb,
        user_data: *mut c_void,
    );
    pub fn tvos_moonlight_destroy(ctx: *mut TvosMoonlightCtx);
    pub fn tvos_moonlight_reset(ctx: *mut TvosMoonlightCtx);
    pub fn tvos_moonlight_feed_rtp(
        ctx: *mut TvosMoonlightCtx,
        pkt: *const u8,
        len: usize,
    ) -> c_int;
    pub fn tvos_moonlight_feed_fec_shard(
        ctx: *mut TvosMoonlightCtx,
        frame_index: u32,
        block_index: u8,
        shard_index: u16,
        nr_data_shards: u16,
        nr_fec_shards: u16,
        shard_data: *const u8,
        shard_len: usize,
        is_eof: c_int,
    ) -> c_int;
    pub fn tvos_moonlight_request_idr(
        ctx: *mut TvosMoonlightCtx,
        frame_index: u32,
        reason: *const c_char,
    );
}

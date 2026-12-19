#ifndef TVOS_MIRACAST_MICE_H
#define TVOS_MIRACAST_MICE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define TVOS_MICE_SOURCE_READY 1u
#define TVOS_MICE_STOP_PROJECTION 2u

#define TVOS_MICE_TLV_FRIENDLY_NAME 0u
#define TVOS_MICE_TLV_RTSP_PORT 2u
#define TVOS_MICE_TLV_SOURCE_ID 3u

#define TVOS_MICE_DEFAULT_RTSP_PORT 7236u
#define TVOS_MIRACAST_MAX_BITRATE 20000000u
#define TVOS_MIRACAST_RTP_REORDER 3u

typedef struct tvos_mice_source_ready {
    char friendly_name[256];
    uint16_t rtsp_port;
    uint8_t source_id[16];
    int has_source_id;
} tvos_mice_source_ready_t;

typedef struct tvos_mice_stream {
    uint8_t *buf;
    size_t len;
    size_t cap;
} tvos_mice_stream_t;

typedef void (*tvos_mice_msg_cb)(
    uint8_t command,
    const uint8_t *tlv_bytes,
    size_t tlv_len,
    void *user_data
);

void tvos_mice_stream_init(tvos_mice_stream_t *s);
void tvos_mice_stream_destroy(tvos_mice_stream_t *s);
void tvos_mice_stream_reset(tvos_mice_stream_t *s);

/* Feeds raw TCP 7250 bytes, invoking cb for each complete message.
 * Returns number of messages parsed, or -1 on invalid MICE header (size < 4) / OOM. */
int tvos_mice_stream_feed(
    tvos_mice_stream_t *s,
    const uint8_t *data,
    size_t len,
    tvos_mice_msg_cb cb,
    void *user_data
);

/* Parses TLVs of a SOURCE_READY message body into out_info. */
void tvos_mice_parse_source_ready(
    const uint8_t *tlv_bytes,
    size_t tlv_len,
    tvos_mice_source_ready_t *out_info
);

/* Builds Microsoft WSC vendor extension (00 01 37 + 0x2001/0x2002/0x2005).
 * Returns written length, or -1 if out_cap is insufficient. */
int tvos_miracast_build_wsc_extension(
    const char *hostname,
    const char *ipv4,
    uint8_t *out_buf,
    size_t out_cap,
    size_t *out_len
);

/* Builds the 128-byte EDID 1.3 1920x1080p60 block with valid checksum. */
void tvos_miracast_build_edid_1080p60(uint8_t out_edid[128]);

/* Formats EDID bytes as "<4-hex block count> <hex>" for wfd_display_edid. */
int tvos_miracast_format_edid_wfd(
    const uint8_t *edid,
    size_t edid_len,
    char *out_str,
    size_t out_cap
);

/* Wi-Fi Display RtspSink (M1-M7) */
typedef void (*tvos_wfd_send_cb)(const uint8_t *data, size_t len, void *user_data);
typedef int (*tvos_wfd_event_cb)(void *user_data);

typedef struct tvos_wfd_rtsp_sink {
    uint16_t rtp_port;
    uint32_t max_bitrate;
    int fps30;
    uint32_t cseq;
    int sent_m2;
    int playing;
    int ended;
    char end_reason[128];
    char url[256];
    char video_format[128];
    char audio_codec[64];
    char session[64];
    uint32_t timeout_secs;
    uint32_t idr_count;
    char pending_methods[16][24];
    uint32_t pending_cseqs[16];
    size_t pending_count;
    uint8_t *rx_buf;
    size_t rx_len;
    size_t rx_cap;
    tvos_wfd_send_cb send_cb;
    tvos_wfd_event_cb before_play_cb;
    tvos_wfd_event_cb on_playing_cb;
    void *user_data;
} tvos_wfd_rtsp_sink_t;

void tvos_wfd_rtsp_sink_init(
    tvos_wfd_rtsp_sink_t *sink,
    uint16_t rtp_port,
    tvos_wfd_send_cb send_cb,
    tvos_wfd_event_cb before_play_cb,
    tvos_wfd_event_cb on_playing_cb,
    void *user_data
);
void tvos_wfd_rtsp_sink_reset(tvos_wfd_rtsp_sink_t *sink);
void tvos_wfd_rtsp_sink_destroy(tvos_wfd_rtsp_sink_t *sink);
int tvos_wfd_rtsp_sink_feed(tvos_wfd_rtsp_sink_t *sink, const uint8_t *data, size_t len);
void tvos_wfd_rtsp_sink_request_idr(tvos_wfd_rtsp_sink_t *sink);
void tvos_wfd_rtsp_sink_teardown(tvos_wfd_rtsp_sink_t *sink);

/* RTP parser & REORDER=3 sequence reorder buffer */
#define TVOS_RTP_SLOT_CAP 8u
#define TVOS_RTP_MAX_PAYLOAD 2048u

typedef struct tvos_rtp_slot {
    int occupied;
    uint16_t seq;
    uint8_t data[TVOS_RTP_MAX_PAYLOAD];
    size_t len;
} tvos_rtp_slot_t;

typedef struct tvos_rtp_order {
    int has_expected;
    uint16_t expected;
    tvos_rtp_slot_t slots[TVOS_RTP_SLOT_CAP];
    size_t waiting_count;
    uint64_t packets_in;
    uint64_t packets_out;
    uint64_t lost_total;
    int idr_needed;
} tvos_rtp_order_t;

typedef void (*tvos_rtp_emit_cb)(const uint8_t *payload, size_t len, void *user_data);

int tvos_miracast_parse_rtp(
    const uint8_t *pkt,
    size_t pkt_len,
    uint16_t *out_seq,
    size_t *out_payload_off,
    size_t *out_payload_len
);

void tvos_miracast_rtp_order_init(tvos_rtp_order_t *order);
void tvos_miracast_rtp_order_reset(tvos_rtp_order_t *order);
uint32_t tvos_miracast_rtp_order_push(
    tvos_rtp_order_t *order,
    uint16_t seq,
    const uint8_t *payload,
    size_t payload_len,
    tvos_rtp_emit_cb emit_cb,
    void *user_data
);

#ifdef __cplusplus
}
#endif

#endif

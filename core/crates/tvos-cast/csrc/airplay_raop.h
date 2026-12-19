#ifndef TVOS_AIRPLAY_RAOP_H
#define TVOS_AIRPLAY_RAOP_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define TVOS_AIRPLAY_KEEP_MAX (8u * 1024u * 1024u)

typedef enum tvos_airplay_state {
    TVOS_AIRPLAY_STATE_IDLE = 0,
    TVOS_AIRPLAY_STATE_OPTIONS = 1,
    TVOS_AIRPLAY_STATE_PAIR_SETUP = 2,
    TVOS_AIRPLAY_STATE_PAIR_VERIFY = 3,
    TVOS_AIRPLAY_STATE_FP_SETUP_1 = 4,
    TVOS_AIRPLAY_STATE_FP_SETUP_2 = 5,
    TVOS_AIRPLAY_STATE_ANNOUNCED = 6,
    TVOS_AIRPLAY_STATE_SETUP = 7,
    TVOS_AIRPLAY_STATE_RECORDING = 8,
    TVOS_AIRPLAY_STATE_TEARDOWN = 9,
    TVOS_AIRPLAY_STATE_ERROR = 10
} tvos_airplay_state_t;

typedef enum tvos_airplay_mode {
    TVOS_AIRPLAY_MODE_NONE = 0,
    TVOS_AIRPLAY_MODE_AUDIO_ONLY = 1,
    TVOS_AIRPLAY_MODE_MIRRORING = 2
} tvos_airplay_mode_t;

typedef struct tvos_airplay_relay {
    uint8_t *kept;
    size_t kept_len;
    size_t kept_cap;
    uint8_t tail[3];
    size_t tail_len;
    uint64_t total_fed_bytes;
    uint64_t sps_resets;
    uint64_t overflow_drops;
} tvos_airplay_relay_t;

typedef struct tvos_airplay_rtsp_req {
    char method[32];
    char uri[128];
    char cseq[32];
    char content_type[96];
    char device_id[64];
    size_t content_length;
    int valid;
} tvos_airplay_rtsp_req_t;

typedef struct tvos_airplay_raop {
    tvos_airplay_state_t state;
    tvos_airplay_mode_t mode;
    char pin[5];
    int pin_required;
    int pin_verified;
    int fairplay_stage;
    uint8_t fairplay_session_key[16];
    char device_name[64];
    uint16_t audio_port;
    uint16_t video_port;
    uint16_t control_port;
    uint16_t timing_port;
    uint32_t session_id;
    tvos_airplay_relay_t relay;
} tvos_airplay_raop_t;

void tvos_airplay_relay_init(tvos_airplay_relay_t *relay);
void tvos_airplay_relay_destroy(tvos_airplay_relay_t *relay);
void tvos_airplay_relay_reset(tvos_airplay_relay_t *relay);

/* Feeds H.264 byte-stream bytes; anchors kept buffer at latest SPS (00 00 01 [07|27|47|67]).
 * Returns 0 on success, -1 on allocation failure. */
int tvos_airplay_relay_feed(tvos_airplay_relay_t *relay, const uint8_t *data, size_t len);

/* Copies currently kept SPS-anchored bytes into out_buf (up to out_cap).
 * Returns total kept_len (or 0 if none). */
size_t tvos_airplay_relay_copy_kept(const tvos_airplay_relay_t *relay, uint8_t *out_buf, size_t out_cap);

void tvos_airplay_generate_pin(uint32_t entropy, char out_pin[5]);

void tvos_airplay_raop_init(tvos_airplay_raop_t *ctx, uint32_t pin_seed, int pin_required);
void tvos_airplay_raop_destroy(tvos_airplay_raop_t *ctx);
void tvos_airplay_raop_reset(tvos_airplay_raop_t *ctx, uint32_t pin_seed, int pin_required);

int tvos_airplay_verify_pin(tvos_airplay_raop_t *ctx, const char *pin);

/* Handles FairPlay /fp-setup stage 1 (16B) and stage 2 (164B) payloads.
 * Writes response bytes to out_resp (if space allows) and sets *out_resp_len.
 * Returns 0 on success, -1 on invalid payload. */
int tvos_airplay_playfair_step(
    tvos_airplay_raop_t *ctx,
    const uint8_t *req_body,
    size_t req_len,
    uint8_t *out_resp,
    size_t out_cap,
    size_t *out_resp_len
);

/* Parses a single RTSP request header+body block and updates the RAOP state machine.
 * Returns:
 *   > 0: number of input bytes consumed (writes formatted RTSP response to out_resp)
 *     0: incomplete RTSP message (need more bytes)
 *    -1: malformed RTSP message or buffer error
 */
int tvos_airplay_feed_rtsp(
    tvos_airplay_raop_t *ctx,
    const uint8_t *data,
    size_t len,
    tvos_airplay_rtsp_req_t *out_parsed,
    uint8_t *out_resp,
    size_t out_resp_cap,
    size_t *out_resp_len
);

#ifdef __cplusplus
}
#endif

#endif

#ifndef TVOS_MOONLIGHT_SHIM_H
#define TVOS_MOONLIGHT_SHIM_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define TVOS_ML_FLAG_CONTAINS_PIC_DATA 0x01u
#define TVOS_ML_FLAG_EOF 0x02u
#define TVOS_ML_FLAG_SOF 0x04u

#define TVOS_ML_MAX_DATA_SHARDS 32u
#define TVOS_ML_MAX_FEC_SHARDS 8u
#define TVOS_ML_MAX_SHARD_BYTES 1600u
#define TVOS_ML_MAX_FRAME_BYTES (2u * 1024u * 1024u)

typedef void (*tvos_ml_frame_cb)(
    uint32_t frame_index,
    const uint8_t *annexb_data,
    size_t len,
    int is_idr,
    void *user_data
);

typedef void (*tvos_ml_idr_cb)(
    uint32_t frame_index,
    const char *reason,
    void *user_data
);

typedef struct tvos_ml_fec_block {
    uint32_t frame_index;
    uint8_t block_index;
    uint16_t nr_data_shards;
    uint16_t nr_fec_shards;
    size_t shard_size;
    uint8_t data_present[TVOS_ML_MAX_DATA_SHARDS];
    uint8_t fec_present[TVOS_ML_MAX_FEC_SHARDS];
    uint8_t data_shards[TVOS_ML_MAX_DATA_SHARDS][TVOS_ML_MAX_SHARD_BYTES];
    size_t data_lens[TVOS_ML_MAX_DATA_SHARDS];
    uint8_t fec_shards[TVOS_ML_MAX_FEC_SHARDS][TVOS_ML_MAX_SHARD_BYTES];
    size_t fec_lens[TVOS_ML_MAX_FEC_SHARDS];
    int active;
    int completed;
} tvos_ml_fec_block_t;

typedef struct tvos_moonlight_ctx {
    int zero_reorder;
    uint32_t current_frame_index;
    int has_frame;
    int frame_is_idr;
    int frame_saw_sof;
    uint8_t *frame_buf;
    size_t frame_len;
    size_t frame_cap;
    uint16_t last_rtp_seq;
    int has_rtp_seq;
    uint64_t packets_received;
    uint64_t frames_assembled;
    uint64_t fec_recovered_shards;
    uint64_t unrecoverable_frames;
    uint64_t idr_requests;
    tvos_ml_fec_block_t fec;
    tvos_ml_frame_cb frame_cb;
    tvos_ml_idr_cb idr_cb;
    void *user_data;
} tvos_moonlight_ctx_t;

void tvos_moonlight_init(
    tvos_moonlight_ctx_t *ctx,
    tvos_ml_frame_cb frame_cb,
    tvos_ml_idr_cb idr_cb,
    void *user_data
);

void tvos_moonlight_destroy(tvos_moonlight_ctx_t *ctx);
void tvos_moonlight_reset(tvos_moonlight_ctx_t *ctx);

/* Feeds a moonlight-common-c compatible RTP + NV_VIDEO_PACKET (12B RTP + 16B NV_VIDEO_PACKET + H.264 slice).
 * Returns 0 on success, -1 on malformed packet. */
int tvos_moonlight_feed_rtp(tvos_moonlight_ctx_t *ctx, const uint8_t *pkt, size_t len);

/* Feeds an explicit FEC data or parity shard for a frame block.
 * shard_index < nr_data_shards -> data shard;
 * shard_index >= nr_data_shards -> parity shard (e.g. XOR parity).
 * Returns:
 *   0 = accepted (no recovery needed yet)
 *   1 = recovered missing data shard via FEC parity
 *  -1 = invalid arguments or unrecoverable loss
 */
int tvos_moonlight_feed_fec_shard(
    tvos_moonlight_ctx_t *ctx,
    uint32_t frame_index,
    uint8_t block_index,
    uint16_t shard_index,
    uint16_t nr_data_shards,
    uint16_t nr_fec_shards,
    const uint8_t *shard_data,
    size_t shard_len,
    int is_eof
);

void tvos_moonlight_request_idr(tvos_moonlight_ctx_t *ctx, uint32_t frame_index, const char *reason);

#ifdef __cplusplus
}
#endif

#endif

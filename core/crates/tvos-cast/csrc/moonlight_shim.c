#include "moonlight_shim.h"

#include <stdlib.h>
#include <string.h>

static int ml_ensure_frame_cap(tvos_moonlight_ctx_t *ctx, size_t needed) {
    if (needed > TVOS_ML_MAX_FRAME_BYTES) {
        return -1;
    }
    if (needed <= ctx->frame_cap) {
        return 0;
    }
    size_t next = ctx->frame_cap ? ctx->frame_cap : 65536u;
    while (next < needed) {
        next *= 2u;
    }
    if (next > TVOS_ML_MAX_FRAME_BYTES) {
        next = TVOS_ML_MAX_FRAME_BYTES;
    }
    uint8_t *p = (uint8_t *)realloc(ctx->frame_buf, next);
    if (!p) {
        return -1;
    }
    ctx->frame_buf = p;
    ctx->frame_cap = next;
    return 0;
}

static int ml_has_idr_nal(const uint8_t *data, size_t len) {
    for (size_t i = 0; i + 3 < len; ++i) {
        if (data[i] == 0x00 && data[i + 1] == 0x00 && data[i + 2] == 0x01) {
            uint8_t nal_type = data[i + 3] & 0x1Fu;
            if (nal_type == 5u || nal_type == 7u) {
                return 1;
            }
        }
    }
    return 0;
}

static int ml_append_slice(tvos_moonlight_ctx_t *ctx, const uint8_t *data, size_t len) {
    if (!data || len == 0) {
        return 0;
    }
    /* Support both raw Annex-B slices and single-NAL / FU-A RFC 6184 payloads */
    int has_start_code = (len >= 3 && data[0] == 0x00 && data[1] == 0x00 &&
                          (data[2] == 0x01 || (len >= 4 && data[2] == 0x00 && data[3] == 0x01)));

    if (has_start_code) {
        if (ml_ensure_frame_cap(ctx, ctx->frame_len + len) != 0) {
            return -1;
        }
        memcpy(ctx->frame_buf + ctx->frame_len, data, len);
        ctx->frame_len += len;
        if (ml_has_idr_nal(data, len)) {
            ctx->frame_is_idr = 1;
        }
        return 0;
    }

    uint8_t nal_hdr = data[0];
    uint8_t nal_type = nal_hdr & 0x1Fu;
    if (nal_type == 28u && len >= 2) {
        /* RFC 6184 FU-A */
        uint8_t fu_hdr = data[1];
        int start_bit = (fu_hdr & 0x80u) != 0;
        uint8_t orig_nal = (uint8_t)((nal_hdr & 0xE0u) | (fu_hdr & 0x1Fu));
        const uint8_t *payload = data + 2;
        size_t plen = len - 2;
        if (start_bit) {
            static const uint8_t sc[4] = {0, 0, 0, 1};
            if (ml_ensure_frame_cap(ctx, ctx->frame_len + 5u + plen) != 0) {
                return -1;
            }
            memcpy(ctx->frame_buf + ctx->frame_len, sc, 4);
            ctx->frame_buf[ctx->frame_len + 4] = orig_nal;
            ctx->frame_len += 5u;
            if ((orig_nal & 0x1Fu) == 5u || (orig_nal & 0x1Fu) == 7u) {
                ctx->frame_is_idr = 1;
            }
        } else {
            if (ml_ensure_frame_cap(ctx, ctx->frame_len + plen) != 0) {
                return -1;
            }
        }
        if (plen > 0) {
            memcpy(ctx->frame_buf + ctx->frame_len, payload, plen);
            ctx->frame_len += plen;
        }
        return 0;
    }

    /* Single NAL without start code: prepend 4-byte Annex-B start code */
    static const uint8_t sc[4] = {0, 0, 0, 1};
    if (ml_ensure_frame_cap(ctx, ctx->frame_len + 4u + len) != 0) {
        return -1;
    }
    memcpy(ctx->frame_buf + ctx->frame_len, sc, 4);
    memcpy(ctx->frame_buf + ctx->frame_len + 4, data, len);
    ctx->frame_len += 4u + len;
    if (nal_type == 5u || nal_type == 7u) {
        ctx->frame_is_idr = 1;
    }
    return 0;
}

static void ml_emit_current_frame(tvos_moonlight_ctx_t *ctx) {
    if (ctx->frame_len > 0 && ctx->frame_cb) {
        ctx->frame_cb(
            ctx->current_frame_index,
            ctx->frame_buf,
            ctx->frame_len,
            ctx->frame_is_idr,
            ctx->user_data
        );
    }
    ctx->frames_assembled += 1;
    ctx->frame_len = 0;
    ctx->frame_is_idr = 0;
    ctx->frame_saw_sof = 0;
}

void tvos_moonlight_init(
    tvos_moonlight_ctx_t *ctx,
    tvos_ml_frame_cb frame_cb,
    tvos_ml_idr_cb idr_cb,
    void *user_data
) {
    memset(ctx, 0, sizeof(*ctx));
    ctx->zero_reorder = 1;
    ctx->frame_cb = frame_cb;
    ctx->idr_cb = idr_cb;
    ctx->user_data = user_data;
}

void tvos_moonlight_destroy(tvos_moonlight_ctx_t *ctx) {
    if (!ctx) {
        return;
    }
    free(ctx->frame_buf);
    memset(ctx, 0, sizeof(*ctx));
}

void tvos_moonlight_reset(tvos_moonlight_ctx_t *ctx) {
    if (!ctx) {
        return;
    }
    ctx->current_frame_index = 0;
    ctx->has_frame = 0;
    ctx->frame_is_idr = 0;
    ctx->frame_saw_sof = 0;
    ctx->frame_len = 0;
    ctx->has_rtp_seq = 0;
    ctx->last_rtp_seq = 0;
    memset(&ctx->fec, 0, sizeof(ctx->fec));
}

void tvos_moonlight_request_idr(tvos_moonlight_ctx_t *ctx, uint32_t frame_index, const char *reason) {
    if (!ctx) {
        return;
    }
    ctx->idr_requests += 1;
    if (ctx->idr_cb) {
        ctx->idr_cb(frame_index, reason ? reason : "idr_requested", ctx->user_data);
    }
}

static uint32_t read_u32_le(const uint8_t *p) {
    return (uint32_t)p[0] |
           ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) |
           ((uint32_t)p[3] << 24);
}

int tvos_moonlight_feed_rtp(tvos_moonlight_ctx_t *ctx, const uint8_t *pkt, size_t len) {
    if (!ctx || !pkt || len < 12u + 16u) {
        return -1;
    }
    if ((pkt[0] >> 6) != 2) {
        return -1;
    }
    int rtp_marker = (pkt[1] & 0x80u) != 0;
    uint16_t rtp_seq = (uint16_t)((pkt[2] << 8) | pkt[3]);
    size_t hdr_off = 12u + 4u * (size_t)(pkt[0] & 0x0Fu);
    size_t end = len;
    if (pkt[0] & 0x10u) {
        if (len < hdr_off + 4u) {
            return -1;
        }
        uint16_t ext_words = (uint16_t)((pkt[hdr_off + 2] << 8) | pkt[hdr_off + 3]);
        hdr_off += 4u + 4u * (size_t)ext_words;
    }
    if ((pkt[0] & 0x20u) && len > 12u) {
        uint8_t pad = pkt[len - 1];
        if (pad > end) {
            return -1;
        }
        end -= pad;
    }
    if (hdr_off + 16u > end) {
        return -1;
    }

    ctx->packets_received += 1;
    const uint8_t *nv = pkt + hdr_off;
    uint32_t frame_index = read_u32_le(nv + 4);
    uint8_t flags = nv[8];
    uint8_t multi_fec_blocks = nv[11];
    uint32_t fec_info = read_u32_le(nv + 12);

    const uint8_t *payload = nv + 16u;
    size_t payload_len = end - (hdr_off + 16u);

    /* Zero-reorder: discard late packets from an older frame rather than buffering */
    if (ctx->has_frame) {
        int32_t diff = (int32_t)(frame_index - ctx->current_frame_index);
        if (diff < 0) {
            return 0;
        }
        if (diff > 0 && ctx->frame_len > 0) {
            /* Previous frame did not see EOF -> unrecoverable frame gap */
            ctx->unrecoverable_frames += 1;
            ctx->frame_len = 0;
            ctx->frame_is_idr = 0;
            ctx->frame_saw_sof = 0;
            tvos_moonlight_request_idr(ctx, frame_index, "incomplete_frame_gap");
        }
    }

    if (ctx->has_rtp_seq) {
        uint16_t seq_delta = (uint16_t)(rtp_seq - ctx->last_rtp_seq);
        if (seq_delta > 1u && seq_delta < 0x8000u && fec_info == 0u) {
            ctx->unrecoverable_frames += 1;
            tvos_moonlight_request_idr(ctx, frame_index, "rtp_packet_loss");
        }
    }
    ctx->has_rtp_seq = 1;
    ctx->last_rtp_seq = rtp_seq;

    if (!ctx->has_frame || frame_index != ctx->current_frame_index) {
        ctx->has_frame = 1;
        ctx->current_frame_index = frame_index;
        ctx->frame_len = 0;
        ctx->frame_is_idr = 0;
        ctx->frame_saw_sof = (flags & TVOS_ML_FLAG_SOF) != 0;
    } else if (flags & TVOS_ML_FLAG_SOF) {
        ctx->frame_saw_sof = 1;
    }

    (void)multi_fec_blocks;

    if ((flags & TVOS_ML_FLAG_CONTAINS_PIC_DATA) || payload_len > 0) {
        if (ml_append_slice(ctx, payload, payload_len) != 0) {
            return -1;
        }
    }

    if ((flags & TVOS_ML_FLAG_EOF) || rtp_marker) {
        ml_emit_current_frame(ctx);
    }

    return 0;
}

static void ml_reset_fec_block(
    tvos_ml_fec_block_t *fec,
    uint32_t frame_index,
    uint8_t block_index,
    uint16_t nr_data_shards,
    uint16_t nr_fec_shards
) {
    memset(fec, 0, sizeof(*fec));
    fec->active = 1;
    fec->frame_index = frame_index;
    fec->block_index = block_index;
    fec->nr_data_shards = nr_data_shards;
    fec->nr_fec_shards = nr_fec_shards;
}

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
) {
    if (!ctx || !shard_data || shard_len == 0 || shard_len > TVOS_ML_MAX_SHARD_BYTES ||
        nr_data_shards == 0 || nr_data_shards > TVOS_ML_MAX_DATA_SHARDS ||
        nr_fec_shards > TVOS_ML_MAX_FEC_SHARDS ||
        shard_index >= (uint16_t)(nr_data_shards + nr_fec_shards)) {
        return -1;
    }

    tvos_ml_fec_block_t *fec = &ctx->fec;
    if (!fec->active || fec->frame_index != frame_index || fec->block_index != block_index) {
        if (fec->active && !fec->completed) {
            ctx->unrecoverable_frames += 1;
            tvos_moonlight_request_idr(ctx, frame_index, "fec_block_incomplete");
        }
        ml_reset_fec_block(fec, frame_index, block_index, nr_data_shards, nr_fec_shards);
        ctx->has_frame = 1;
        ctx->current_frame_index = frame_index;
        ctx->frame_len = 0;
        ctx->frame_is_idr = 0;
    }

    if (shard_len > fec->shard_size) {
        fec->shard_size = shard_len;
    }

    if (shard_index < nr_data_shards) {
        if (!fec->data_present[shard_index]) {
            fec->data_present[shard_index] = 1;
            memcpy(fec->data_shards[shard_index], shard_data, shard_len);
            fec->data_lens[shard_index] = shard_len;
        }
    } else {
        uint16_t fidx = (uint16_t)(shard_index - nr_data_shards);
        if (!fec->fec_present[fidx]) {
            fec->fec_present[fidx] = 1;
            memcpy(fec->fec_shards[fidx], shard_data, shard_len);
            fec->fec_lens[fidx] = shard_len;
        }
    }

    uint16_t missing_count = 0;
    int missing_idx = -1;
    for (uint16_t i = 0; i < nr_data_shards; ++i) {
        if (!fec->data_present[i]) {
            missing_count += 1;
            missing_idx = (int)i;
        }
    }

    uint16_t fec_received = 0;
    int first_fec_idx = -1;
    for (uint16_t i = 0; i < nr_fec_shards; ++i) {
        if (fec->fec_present[i]) {
            fec_received += 1;
            if (first_fec_idx < 0) {
                first_fec_idx = (int)i;
            }
        }
    }

    int recovered = 0;
    if (missing_count == 1 && fec_received >= 1 && missing_idx >= 0 && first_fec_idx >= 0) {
        size_t sz = fec->fec_lens[first_fec_idx];
        if (sz < fec->shard_size) {
            sz = fec->shard_size;
        }
        uint8_t *dst = fec->data_shards[missing_idx];
        memcpy(dst, fec->fec_shards[first_fec_idx], sz);
        for (uint16_t i = 0; i < nr_data_shards; ++i) {
            if ((int)i == missing_idx) {
                continue;
            }
            for (size_t b = 0; b < sz; ++b) {
                dst[b] ^= fec->data_shards[i][b];
            }
        }
        fec->data_present[missing_idx] = 1;
        fec->data_lens[missing_idx] = sz;
        ctx->fec_recovered_shards += 1;
        missing_count = 0;
        recovered = 1;
    }

    if (missing_count == 0 && !fec->completed) {
        fec->completed = 1;
        ctx->frame_len = 0;
        ctx->frame_is_idr = 0;
        for (uint16_t i = 0; i < nr_data_shards; ++i) {
            if (i == 0) {
                if (ml_append_slice(ctx, fec->data_shards[i], fec->data_lens[i]) != 0) {
                    return -1;
                }
            } else {
                size_t slen = fec->data_lens[i];
                if (ml_ensure_frame_cap(ctx, ctx->frame_len + slen) != 0) {
                    return -1;
                }
                memcpy(ctx->frame_buf + ctx->frame_len, fec->data_shards[i], slen);
                ctx->frame_len += slen;
                if (ml_has_idr_nal(ctx->frame_buf, ctx->frame_len)) {
                    ctx->frame_is_idr = 1;
                }
            }
        }
        if (is_eof || recovered) {
            ml_emit_current_frame(ctx);
        }
        return recovered ? 1 : 0;
    }

    if (is_eof && missing_count > fec_received) {
        ctx->unrecoverable_frames += 1;
        tvos_moonlight_request_idr(ctx, frame_index, "fec_unrecoverable_loss");
        return -1;
    }

    return 0;
}

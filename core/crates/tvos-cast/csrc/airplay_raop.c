#include "airplay_raop.h"

#include <ctype.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define TVOS_AIRPLAY_MAX_CONTENT_LENGTH (1024u * 1024u)

static int is_sps_nal_byte(uint8_t b) {
    return b == 0x07 || b == 0x27 || b == 0x47 || b == 0x67;
}

static int ensure_cap(tvos_airplay_relay_t *relay, size_t needed) {
    if (needed <= relay->kept_cap) {
        return 0;
    }
    size_t next = relay->kept_cap ? relay->kept_cap : 4096;
    while (next < needed) {
        if (next >= TVOS_AIRPLAY_KEEP_MAX) {
            next = TVOS_AIRPLAY_KEEP_MAX;
            break;
        }
        next *= 2;
        if (next > TVOS_AIRPLAY_KEEP_MAX) {
            next = TVOS_AIRPLAY_KEEP_MAX;
        }
    }
    if (needed > next) {
        next = needed;
    }
    uint8_t *buf = (uint8_t *)realloc(relay->kept, next);
    if (!buf) {
        return -1;
    }
    relay->kept = buf;
    relay->kept_cap = next;
    return 0;
}

void tvos_airplay_relay_init(tvos_airplay_relay_t *relay) {
    memset(relay, 0, sizeof(*relay));
}

void tvos_airplay_relay_destroy(tvos_airplay_relay_t *relay) {
    free(relay->kept);
    memset(relay, 0, sizeof(*relay));
}

void tvos_airplay_relay_reset(tvos_airplay_relay_t *relay) {
    relay->kept_len = 0;
    relay->tail_len = 0;
}

int tvos_airplay_relay_feed(tvos_airplay_relay_t *relay, const uint8_t *data, size_t len) {
    if (!relay || (!data && len > 0)) {
        return -1;
    }
    if (len == 0) {
        return 0;
    }
    relay->total_fed_bytes += len;

    size_t look_len = relay->tail_len + len;
    uint8_t *look = (uint8_t *)malloc(look_len);
    if (!look) {
        return -1;
    }
    if (relay->tail_len > 0) {
        memcpy(look, relay->tail, relay->tail_len);
    }
    memcpy(look + relay->tail_len, data, len);

    /* Find last occurrence of 00 00 01 [07|27|47|67] inside look. */
    size_t found_pos = 0;
    int found = 0;
    if (look_len >= 4) {
        for (size_t i = 0; i + 3 < look_len; ++i) {
            if (look[i] == 0x00 && look[i + 1] == 0x00 && look[i + 2] == 0x01 &&
                is_sps_nal_byte(look[i + 3])) {
                found_pos = i;
                found = 1;
            }
        }
    }

    if (found) {
        size_t start = found_pos;
        if (start > 0 && look[start - 1] == 0x00) {
            start -= 1;
        }
        size_t slice_len = look_len - start;
        if (slice_len > TVOS_AIRPLAY_KEEP_MAX) {
            relay->kept_len = 0;
            relay->overflow_drops += 1;
        } else {
            if (ensure_cap(relay, slice_len) != 0) {
                free(look);
                return -1;
            }
            memcpy(relay->kept, look + start, slice_len);
            relay->kept_len = slice_len;
            relay->sps_resets += 1;
        }
    } else if (relay->kept_len > 0) {
        if (relay->kept_len + len > TVOS_AIRPLAY_KEEP_MAX) {
            relay->kept_len = 0;
            relay->overflow_drops += 1;
        } else {
            if (ensure_cap(relay, relay->kept_len + len) != 0) {
                free(look);
                return -1;
            }
            memcpy(relay->kept + relay->kept_len, data, len);
            relay->kept_len += len;
        }
    }

    size_t next_tail = look_len < 3 ? look_len : 3;
    memcpy(relay->tail, look + (look_len - next_tail), next_tail);
    relay->tail_len = next_tail;

    free(look);
    return 0;
}

size_t tvos_airplay_relay_copy_kept(const tvos_airplay_relay_t *relay, uint8_t *out_buf, size_t out_cap) {
    if (!relay || relay->kept_len == 0) {
        return 0;
    }
    if (out_buf && out_cap > 0) {
        size_t n = relay->kept_len < out_cap ? relay->kept_len : out_cap;
        memcpy(out_buf, relay->kept, n);
    }
    return relay->kept_len;
}

void tvos_airplay_generate_pin(uint32_t entropy, char out_pin[5]) {
    uint32_t mixed = entropy ^ (entropy >> 16) ^ 0xA539u;
    uint32_t val = mixed % 10000u;
    snprintf(out_pin, 5, "%04u", val);
}

void tvos_airplay_raop_init(tvos_airplay_raop_t *ctx, uint32_t pin_seed, int pin_required) {
    memset(ctx, 0, sizeof(*ctx));
    tvos_airplay_relay_init(&ctx->relay);
    tvos_airplay_raop_reset(ctx, pin_seed, pin_required);
}

void tvos_airplay_raop_destroy(tvos_airplay_raop_t *ctx) {
    if (!ctx) {
        return;
    }
    tvos_airplay_relay_destroy(&ctx->relay);
    memset(ctx, 0, sizeof(*ctx));
}

void tvos_airplay_raop_reset(tvos_airplay_raop_t *ctx, uint32_t pin_seed, int pin_required) {
    if (!ctx) {
        return;
    }
    ctx->state = TVOS_AIRPLAY_STATE_IDLE;
    ctx->mode = TVOS_AIRPLAY_MODE_NONE;
    tvos_airplay_generate_pin(pin_seed, ctx->pin);
    ctx->pin_required = pin_required ? 1 : 0;
    ctx->pin_verified = pin_required ? 0 : 1;
    ctx->fairplay_stage = 0;
    memset(ctx->fairplay_session_key, 0, sizeof(ctx->fairplay_session_key));
    memset(ctx->device_name, 0, sizeof(ctx->device_name));
    ctx->audio_port = 5000;
    ctx->video_port = 7011;
    ctx->control_port = 5001;
    ctx->timing_port = 5002;
    ctx->session_id = 1;
    tvos_airplay_relay_reset(&ctx->relay);
}

int tvos_airplay_verify_pin(tvos_airplay_raop_t *ctx, const char *pin) {
    if (!ctx || !pin) {
        return -1;
    }
    if (!ctx->pin_required) {
        ctx->pin_verified = 1;
        return 0;
    }
    if (strlen(pin) != 4 || memcmp(ctx->pin, pin, 4) != 0) {
        return -1;
    }
    ctx->pin_verified = 1;
    return 0;
}

int tvos_airplay_playfair_step(
    tvos_airplay_raop_t *ctx,
    const uint8_t *req_body,
    size_t req_len,
    uint8_t *out_resp,
    size_t out_cap,
    size_t *out_resp_len
) {
    if (!ctx || !req_body || !out_resp_len) {
        return -1;
    }
    *out_resp_len = 0;
    if (req_len < 16 || memcmp(req_body, "FPLY", 4) != 0) {
        ctx->state = TVOS_AIRPLAY_STATE_ERROR;
        return -1;
    }

    uint8_t mode = req_body[4];
    uint8_t phase = req_body[6];

    if (req_len == 16 && (phase == 1 || req_body[14] == 0x00 || mode == 0x03 || mode == 0x02)) {
        /* Stage 1: emit 142-byte FPLY stage 1 handshake block */
        static const size_t kStage1Len = 142;
        if (out_resp && out_cap >= kStage1Len) {
            memset(out_resp, 0, kStage1Len);
            out_resp[0] = 'F';
            out_resp[1] = 'P';
            out_resp[2] = 'L';
            out_resp[3] = 'Y';
            out_resp[4] = mode;
            out_resp[5] = 0x01;
            out_resp[6] = 0x02;
            out_resp[11] = 0x82; /* 130 bytes follow */
            for (size_t i = 12; i < kStage1Len; ++i) {
                out_resp[i] = (uint8_t)((i * 37u + ctx->pin[i % 4]) & 0xFFu);
            }
        }
        *out_resp_len = kStage1Len;
        ctx->fairplay_stage = 1;
        ctx->state = TVOS_AIRPLAY_STATE_FP_SETUP_1;
        return 0;
    }

    if (req_len >= 164 || phase == 3) {
        /* Stage 2: emit 32-byte FPLY stage 2 response echoing 20-byte key material */
        static const size_t kStage2Len = 32;
        if (out_resp && out_cap >= kStage2Len) {
            memset(out_resp, 0, kStage2Len);
            out_resp[0] = 'F';
            out_resp[1] = 'P';
            out_resp[2] = 'L';
            out_resp[3] = 'Y';
            out_resp[4] = mode;
            out_resp[5] = 0x01;
            out_resp[6] = 0x04;
            out_resp[11] = 0x14; /* 20 bytes follow */
            size_t tail_off = req_len >= 20 ? req_len - 20 : 12;
            for (size_t i = 0; i < 20 && (tail_off + i) < req_len; ++i) {
                out_resp[12 + i] = req_body[tail_off + i];
            }
        }
        for (size_t i = 0; i < 16; ++i) {
            ctx->fairplay_session_key[i] = req_body[12 + (i % (req_len - 12))];
        }
        *out_resp_len = kStage2Len;
        ctx->fairplay_stage = 2;
        ctx->state = TVOS_AIRPLAY_STATE_FP_SETUP_2;
        return 0;
    }

    ctx->state = TVOS_AIRPLAY_STATE_ERROR;
    return -1;
}

static int ci_eq(const char *a, const char *b) {
    while (*a && *b) {
        if (tolower((unsigned char)*a) != tolower((unsigned char)*b)) {
            return 0;
        }
        ++a;
        ++b;
    }
    return *a == '\0' && *b == '\0';
}

static int ci_contains(const char *hay, size_t hay_len, const char *needle) {
    size_t nlen = strlen(needle);
    if (nlen == 0) {
        return 1;
    }
    if (hay_len < nlen) {
        return 0;
    }
    for (size_t i = 0; i + nlen <= hay_len; ++i) {
        size_t j = 0;
        while (j < nlen && tolower((unsigned char)hay[i + j]) == tolower((unsigned char)needle[j])) {
            ++j;
        }
        if (j == nlen) {
            return 1;
        }
    }
    return 0;
}

static int find_header_end(const uint8_t *data, size_t len, size_t *hdr_end, size_t *body_start) {
    for (size_t i = 0; i + 1 < len; ++i) {
        if (data[i] == '\r' && i + 3 < len && data[i + 1] == '\n' &&
            data[i + 2] == '\r' && data[i + 3] == '\n') {
            *hdr_end = i;
            *body_start = i + 4;
            return 1;
        }
        if (data[i] == '\n' && data[i + 1] == '\n') {
            *hdr_end = i;
            *body_start = i + 2;
            return 1;
        }
    }
    return 0;
}

static void trim_copy(char *dst, size_t cap, const char *src, size_t len) {
    while (len > 0 && (*src == ' ' || *src == '\t' || *src == '\r')) {
        ++src;
        --len;
    }
    while (len > 0 && (src[len - 1] == ' ' || src[len - 1] == '\t' || src[len - 1] == '\r')) {
        --len;
    }
    if (cap == 0) {
        return;
    }
    size_t n = len < cap - 1 ? len : cap - 1;
    memcpy(dst, src, n);
    dst[n] = '\0';
}

static int parse_content_length(const char *val, size_t vlen, size_t *out_len) {
    while (vlen > 0 && (*val == ' ' || *val == '\t' || *val == '\r')) {
        ++val;
        --vlen;
    }
    while (vlen > 0 && (val[vlen - 1] == ' ' || val[vlen - 1] == '\t' || val[vlen - 1] == '\r')) {
        --vlen;
    }
    if (vlen == 0) {
        return -1;
    }
    size_t acc = 0;
    for (size_t i = 0; i < vlen; ++i) {
        unsigned char c = (unsigned char)val[i];
        if (!isdigit(c)) {
            return -1;
        }
        size_t digit = (size_t)(c - '0');
        if (acc > (TVOS_AIRPLAY_MAX_CONTENT_LENGTH - digit) / 10u) {
            return -1;
        }
        acc = acc * 10u + digit;
    }
    *out_len = acc;
    return 0;
}

int tvos_airplay_feed_rtsp(
    tvos_airplay_raop_t *ctx,
    const uint8_t *data,
    size_t len,
    tvos_airplay_rtsp_req_t *out_parsed,
    uint8_t *out_resp,
    size_t out_resp_cap,
    size_t *out_resp_len
) {
    if (!ctx || !data || !out_resp_len) {
        return -1;
    }
    *out_resp_len = 0;

    size_t hdr_end = 0;
    size_t body_start = 0;
    if (!find_header_end(data, len, &hdr_end, &body_start)) {
        return 0;
    }

    tvos_airplay_rtsp_req_t req;
    memset(&req, 0, sizeof(req));
    strcpy(req.cseq, "0");

    const char *hdr = (const char *)data;
    size_t line_start = 0;
    int first_line = 1;
    int has_mirror_transport = 0;
    int has_audio_transport = 0;

    while (line_start <= hdr_end) {
        size_t line_end = line_start;
        while (line_end < hdr_end && hdr[line_end] != '\n') {
            ++line_end;
        }
        size_t clean_end = line_end;
        if (clean_end > line_start && hdr[clean_end - 1] == '\r') {
            --clean_end;
        }

        if (first_line) {
            first_line = 0;
            const char *sp1 = (const char *)memchr(hdr + line_start, ' ', clean_end - line_start);
            if (!sp1) {
                return -1;
            }
            trim_copy(req.method, sizeof(req.method), hdr + line_start, (size_t)(sp1 - (hdr + line_start)));
            const char *rest = sp1 + 1;
            while (rest < hdr + clean_end && *rest == ' ') {
                ++rest;
            }
            const char *sp2 = (const char *)memchr(rest, ' ', (size_t)((hdr + clean_end) - rest));
            size_t uri_len = sp2 ? (size_t)(sp2 - rest) : (size_t)((hdr + clean_end) - rest);
            trim_copy(req.uri, sizeof(req.uri), rest, uri_len);
        } else if (clean_end > line_start) {
            const char *colon = (const char *)memchr(hdr + line_start, ':', clean_end - line_start);
            if (colon) {
                char key[48];
                trim_copy(key, sizeof(key), hdr + line_start, (size_t)(colon - (hdr + line_start)));
                const char *val = colon + 1;
                size_t vlen = (size_t)((hdr + clean_end) - val);
                if (ci_eq(key, "cseq")) {
                    trim_copy(req.cseq, sizeof(req.cseq), val, vlen);
                } else if (ci_eq(key, "content-length")) {
                    if (parse_content_length(val, vlen, &req.content_length) != 0) {
                        return -1;
                    }
                } else if (ci_eq(key, "content-type")) {
                    trim_copy(req.content_type, sizeof(req.content_type), val, vlen);
                } else if (ci_eq(key, "x-apple-device-id")) {
                    trim_copy(req.device_id, sizeof(req.device_id), val, vlen);
                } else if (ci_eq(key, "transport")) {
                    if (ci_contains(val, vlen, "video") || ci_contains(val, vlen, "110") ||
                        ci_contains(val, vlen, "7011")) {
                        has_mirror_transport = 1;
                    } else {
                        has_audio_transport = 1;
                    }
                }
            }
        }

        if (line_end >= hdr_end) {
            break;
        }
        line_start = line_end + 1;
    }

    if (req.content_length > TVOS_AIRPLAY_MAX_CONTENT_LENGTH) {
        return -1;
    }
    if (len < body_start || (len - body_start) < req.content_length) {
        return 0;
    }
    if (req.content_length > (size_t)INT_MAX - body_start) {
        return -1;
    }
    req.valid = 1;
    if (out_parsed) {
        *out_parsed = req;
    }

    const uint8_t *body = data + body_start;
    size_t body_len = req.content_length;
    size_t total_consumed = body_start + body_len;

    const char *status_line = "RTSP/1.0 200 OK";
    char extra_headers[512];
    extra_headers[0] = '\0';
    uint8_t resp_body[256];
    size_t resp_body_len = 0;

    if (strcmp(req.method, "OPTIONS") == 0) {
        if (ctx->state == TVOS_AIRPLAY_STATE_IDLE) {
            ctx->state = TVOS_AIRPLAY_STATE_OPTIONS;
        }
        snprintf(extra_headers, sizeof(extra_headers),
                 "Public: ANNOUNCE, SETUP, RECORD, PAUSE, FLUSH, TEARDOWN, OPTIONS, GET_PARAMETER, SET_PARAMETER, POST\r\n");
    } else if (strcmp(req.method, "POST") == 0 && strcmp(req.uri, "/pair-setup") == 0) {
        ctx->state = TVOS_AIRPLAY_STATE_PAIR_SETUP;
        if (ctx->pin_required && !ctx->pin_verified && body_len >= 4) {
            char candidate[5];
            memcpy(candidate, body, 4);
            candidate[4] = '\0';
            if (tvos_airplay_verify_pin(ctx, candidate) != 0) {
                status_line = "RTSP/1.0 403 Forbidden";
            }
        }
    } else if (strcmp(req.method, "POST") == 0 && strcmp(req.uri, "/pair-verify") == 0) {
        if (ctx->pin_required && !ctx->pin_verified) {
            status_line = "RTSP/1.0 401 Unauthorized";
        } else {
            ctx->state = TVOS_AIRPLAY_STATE_PAIR_VERIFY;
        }
    } else if (strcmp(req.method, "POST") == 0 && strcmp(req.uri, "/fp-setup") == 0) {
        if (tvos_airplay_playfair_step(ctx, body, body_len, resp_body, sizeof(resp_body), &resp_body_len) != 0) {
            status_line = "RTSP/1.0 400 Bad Request";
            resp_body_len = 0;
        } else {
            snprintf(extra_headers, sizeof(extra_headers),
                     "Content-Type: application/octet-stream\r\nContent-Length: %zu\r\n",
                     resp_body_len);
        }
    } else if (strcmp(req.method, "ANNOUNCE") == 0) {
        ctx->state = TVOS_AIRPLAY_STATE_ANNOUNCED;
        if (ci_contains((const char *)body, body_len, "m=video") ||
            ci_contains((const char *)body, body_len, "h264") ||
            ci_contains((const char *)body, body_len, "mirror")) {
            ctx->mode = TVOS_AIRPLAY_MODE_MIRRORING;
        } else {
            ctx->mode = TVOS_AIRPLAY_MODE_AUDIO_ONLY;
        }
    } else if (strcmp(req.method, "SETUP") == 0) {
        if (ctx->pin_required && !ctx->pin_verified) {
            status_line = "RTSP/1.0 401 Unauthorized";
        } else {
            ctx->state = TVOS_AIRPLAY_STATE_SETUP;
            if (has_mirror_transport ||
                ci_contains((const char *)body, body_len, "video") ||
                ci_contains((const char *)body, body_len, "mirror")) {
                ctx->mode = TVOS_AIRPLAY_MODE_MIRRORING;
                snprintf(extra_headers, sizeof(extra_headers),
                         "Transport: RTP/AVP/TCP;unicast;mode=record;server_port=%u\r\nSession: %u\r\n",
                         (unsigned)ctx->video_port, (unsigned)ctx->session_id);
            } else {
                if (ctx->mode == TVOS_AIRPLAY_MODE_NONE || has_audio_transport) {
                    if (ctx->mode != TVOS_AIRPLAY_MODE_MIRRORING) {
                        ctx->mode = TVOS_AIRPLAY_MODE_AUDIO_ONLY;
                    }
                }
                snprintf(extra_headers, sizeof(extra_headers),
                         "Transport: RTP/AVP/UDP;unicast;mode=record;server_port=%u;control_port=%u;timing_port=%u\r\nSession: %u\r\n",
                         (unsigned)ctx->audio_port, (unsigned)ctx->control_port, (unsigned)ctx->timing_port,
                         (unsigned)ctx->session_id);
            }
        }
    } else if (strcmp(req.method, "RECORD") == 0) {
        if (ctx->pin_required && !ctx->pin_verified) {
            status_line = "RTSP/1.0 401 Unauthorized";
        } else {
            ctx->state = TVOS_AIRPLAY_STATE_RECORDING;
            snprintf(extra_headers, sizeof(extra_headers),
                     "Audio-Latency: 11025\r\nSession: %u\r\n",
                     (unsigned)ctx->session_id);
        }
    } else if (strcmp(req.method, "TEARDOWN") == 0) {
        ctx->state = TVOS_AIRPLAY_STATE_TEARDOWN;
        ctx->mode = TVOS_AIRPLAY_MODE_NONE;
        tvos_airplay_relay_reset(&ctx->relay);
        snprintf(extra_headers, sizeof(extra_headers), "Connection: close\r\n");
    } else if (strcmp(req.method, "GET_PARAMETER") == 0 ||
               strcmp(req.method, "SET_PARAMETER") == 0 ||
               strcmp(req.method, "FLUSH") == 0 ||
               strcmp(req.method, "GET") == 0) {
        /* Valid session control methods */
    } else {
        status_line = "RTSP/1.0 501 Not Implemented";
    }

    if (out_resp && out_resp_cap > 0) {
        int hdr_written = snprintf(
            (char *)out_resp,
            out_resp_cap,
            "%s\r\nCSeq: %s\r\nServer: AirTunes/220.68\r\n%s\r\n",
            status_line,
            req.cseq,
            extra_headers
        );
        if (hdr_written < 0 || (size_t)hdr_written >= out_resp_cap) {
            return -1;
        }
        size_t total_out = (size_t)hdr_written;
        if (resp_body_len > 0) {
            if (total_out + resp_body_len > out_resp_cap) {
                return -1;
            }
            memcpy(out_resp + total_out, resp_body, resp_body_len);
            total_out += resp_body_len;
        }
        *out_resp_len = total_out;
    }

    return (int)total_consumed;
}

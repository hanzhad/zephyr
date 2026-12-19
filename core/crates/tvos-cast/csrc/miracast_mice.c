#include "miracast_mice.h"

#include <ctype.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define TVOS_WFD_MAX_CONTENT_LENGTH (1024u * 1024u)

static int grow_buf(uint8_t **buf, size_t *cap, size_t needed) {
    if (needed <= *cap) {
        return 0;
    }
    size_t next = *cap ? *cap : 4096;
    while (next < needed) {
        next *= 2;
    }
    uint8_t *p = (uint8_t *)realloc(*buf, next);
    if (!p) {
        return -1;
    }
    *buf = p;
    *cap = next;
    return 0;
}

void tvos_mice_stream_init(tvos_mice_stream_t *s) {
    memset(s, 0, sizeof(*s));
}

void tvos_mice_stream_destroy(tvos_mice_stream_t *s) {
    if (!s) {
        return;
    }
    free(s->buf);
    memset(s, 0, sizeof(*s));
}

void tvos_mice_stream_reset(tvos_mice_stream_t *s) {
    if (s) {
        s->len = 0;
    }
}

int tvos_mice_stream_feed(
    tvos_mice_stream_t *s,
    const uint8_t *data,
    size_t len,
    tvos_mice_msg_cb cb,
    void *user_data
) {
    if (!s || (!data && len > 0)) {
        return -1;
    }
    if (len > 0) {
        if (grow_buf(&s->buf, &s->cap, s->len + len) != 0) {
            return -1;
        }
        memcpy(s->buf + s->len, data, len);
        s->len += len;
    }

    int count = 0;
    while (s->len >= 4) {
        uint16_t size = (uint16_t)((s->buf[0] << 8) | s->buf[1]);
        if (size < 4) {
            return -1;
        }
        if (s->len < size) {
            break;
        }
        uint8_t command = s->buf[3];
        if (cb) {
            cb(command, s->buf + 4, (size_t)size - 4u, user_data);
        }
        size_t rem = s->len - size;
        if (rem > 0) {
            memmove(s->buf, s->buf + size, rem);
        }
        s->len = rem;
        count += 1;
    }
    return count;
}

static size_t append_utf8(char *dst, size_t pos, size_t cap, uint32_t cp) {
    if (cp < 0x80u) {
        if (pos + 1 < cap) {
            dst[pos++] = (char)cp;
        }
    } else if (cp < 0x800u) {
        if (pos + 2 < cap) {
            dst[pos++] = (char)(0xC0u | (cp >> 6));
            dst[pos++] = (char)(0x80u | (cp & 0x3Fu));
        }
    } else if (cp < 0x10000u) {
        if (pos + 3 < cap) {
            dst[pos++] = (char)(0xE0u | (cp >> 12));
            dst[pos++] = (char)(0x80u | ((cp >> 6) & 0x3Fu));
            dst[pos++] = (char)(0x80u | (cp & 0x3Fu));
        }
    } else if (cp <= 0x10FFFFu) {
        if (pos + 4 < cap) {
            dst[pos++] = (char)(0xF0u | (cp >> 18));
            dst[pos++] = (char)(0x80u | ((cp >> 12) & 0x3Fu));
            dst[pos++] = (char)(0x80u | ((cp >> 6) & 0x3Fu));
            dst[pos++] = (char)(0x80u | (cp & 0x3Fu));
        }
    }
    return pos;
}

void tvos_mice_parse_source_ready(
    const uint8_t *tlv_bytes,
    size_t tlv_len,
    tvos_mice_source_ready_t *out_info
) {
    if (!out_info) {
        return;
    }
    memset(out_info, 0, sizeof(*out_info));
    out_info->rtsp_port = TVOS_MICE_DEFAULT_RTSP_PORT;
    if (!tlv_bytes) {
        return;
    }

    size_t i = 0;
    while (i + 3 <= tlv_len) {
        uint8_t t = tlv_bytes[i];
        uint16_t n = (uint16_t)((tlv_bytes[i + 1] << 8) | tlv_bytes[i + 2]);
        if (i + 3 + n > tlv_len) {
            break;
        }
        const uint8_t *v = tlv_bytes + i + 3;
        if (t == TVOS_MICE_TLV_FRIENDLY_NAME) {
            size_t off = 0;
            if (n >= 2 && v[0] == 0xFF && v[1] == 0xFE) {
                off = 2; /* UTF-16LE BOM */
            }
            size_t pos = 0;
            while (off + 1 < n) {
                uint16_t u1 = (uint16_t)(v[off] | (v[off + 1] << 8));
                off += 2;
                if (u1 == 0) {
                    continue;
                }
                uint32_t cp = u1;
                if (u1 >= 0xD800u && u1 <= 0xDBFFu && off + 1 < n) {
                    uint16_t u2 = (uint16_t)(v[off] | (v[off + 1] << 8));
                    if (u2 >= 0xDC00u && u2 <= 0xDFFFu) {
                        off += 2;
                        cp = 0x10000u + (((uint32_t)(u1 - 0xD800u) << 10) | (uint32_t)(u2 - 0xDC00u));
                    }
                }
                pos = append_utf8(out_info->friendly_name, pos, sizeof(out_info->friendly_name), cp);
            }
            out_info->friendly_name[pos] = '\0';
        } else if (t == TVOS_MICE_TLV_RTSP_PORT && n == 2) {
            out_info->rtsp_port = (uint16_t)((v[0] << 8) | v[1]);
        } else if (t == TVOS_MICE_TLV_SOURCE_ID && n <= 16) {
            memcpy(out_info->source_id, v, n);
            out_info->has_source_id = 1;
        }
        i += 3 + n;
    }
}

static size_t write_wsc_tlv(uint8_t *dst, uint16_t t, const uint8_t *v, uint16_t l) {
    dst[0] = (uint8_t)(t >> 8);
    dst[1] = (uint8_t)(t & 0xFF);
    dst[2] = (uint8_t)(l >> 8);
    dst[3] = (uint8_t)(l & 0xFF);
    memcpy(dst + 4, v, l);
    return 4u + l;
}

int tvos_miracast_build_wsc_extension(
    const char *hostname,
    const char *ipv4,
    uint8_t *out_buf,
    size_t out_cap,
    size_t *out_len
) {
    if (!ipv4 || !out_buf || !out_len) {
        return -1;
    }
    char host_ascii[128];
    size_t hlen = 0;
    if (hostname) {
        for (size_t i = 0; hostname[i] != '\0' && hlen + 1 < sizeof(host_ascii); ++i) {
            unsigned char c = (unsigned char)hostname[i];
            if (c < 0x80u) {
                host_ascii[hlen++] = (char)c;
            }
        }
    }
    if (hlen == 0) {
        memcpy(host_ascii, "mediastick", 10);
        hlen = 10;
    }
    size_t ilen = strlen(ipv4);
    size_t needed = 3u + (4u + 1u) + (4u + hlen) + (4u + ilen);
    if (out_cap < needed) {
        return -1;
    }

    size_t pos = 0;
    out_buf[pos++] = 0x00;
    out_buf[pos++] = 0x01;
    out_buf[pos++] = 0x37;
    uint8_t cap_val = 0x05;
    pos += write_wsc_tlv(out_buf + pos, 0x2001u, &cap_val, 1);
    pos += write_wsc_tlv(out_buf + pos, 0x2002u, (const uint8_t *)host_ascii, (uint16_t)hlen);
    pos += write_wsc_tlv(out_buf + pos, 0x2005u, (const uint8_t *)ipv4, (uint16_t)ilen);
    *out_len = pos;
    return 0;
}

static void write_edid_dtd(
    uint8_t *dst,
    uint16_t clock_10khz,
    uint16_t h,
    uint16_t hblank,
    uint16_t v,
    uint16_t vblank,
    uint16_t hoff,
    uint16_t hwidth,
    uint16_t voff,
    uint16_t vwidth,
    uint16_t mm_w,
    uint16_t mm_h
) {
    dst[0] = (uint8_t)(clock_10khz & 0xFFu);
    dst[1] = (uint8_t)(clock_10khz >> 8);
    dst[2] = (uint8_t)(h & 0xFFu);
    dst[3] = (uint8_t)(hblank & 0xFFu);
    dst[4] = (uint8_t)(((h >> 8) << 4) | (hblank >> 8));
    dst[5] = (uint8_t)(v & 0xFFu);
    dst[6] = (uint8_t)(vblank & 0xFFu);
    dst[7] = (uint8_t)(((v >> 8) << 4) | (vblank >> 8));
    dst[8] = (uint8_t)(hoff & 0xFFu);
    dst[9] = (uint8_t)(hwidth & 0xFFu);
    dst[10] = (uint8_t)(((voff & 0x0Fu) << 4) | (vwidth & 0x0Fu));
    dst[11] = (uint8_t)(((hoff >> 8) << 6) | ((hwidth >> 8) << 4) | ((voff >> 4) << 2) | (vwidth >> 4));
    dst[12] = (uint8_t)(mm_w & 0xFFu);
    dst[13] = (uint8_t)(mm_h & 0xFFu);
    dst[14] = (uint8_t)(((mm_w >> 8) << 4) | (mm_h >> 8));
    dst[15] = 0;
    dst[16] = 0;
    dst[17] = 0x1E;
}

void tvos_miracast_build_edid_1080p60(uint8_t b[128]) {
    static const uint8_t hdr[8] = {0, 255, 255, 255, 255, 255, 255, 0};
    static const uint8_t chrom[10] = {0xEE, 0x91, 0xA3, 0x54, 0x4C, 0x99, 0x26, 0x0F, 0x50, 0x54};

    memset(b, 0, 128);
    memcpy(b, hdr, 8);
    uint16_t mfg = (uint16_t)((('M' - 64) << 10) | (('S' - 64) << 5) | ('K' - 64));
    b[8] = (uint8_t)(mfg >> 8);
    b[9] = (uint8_t)(mfg & 0xFFu);
    b[10] = 1;
    b[11] = 0;
    b[12] = 1;
    b[13] = 0;
    b[14] = 0;
    b[15] = 0;
    b[16] = 1;
    b[17] = 34; /* week 1, 2024 */
    b[18] = 1;
    b[19] = 3; /* EDID 1.3 */
    b[20] = 0x80;
    b[21] = 52;
    b[22] = 29;
    b[23] = 0x78;
    b[24] = 0x06;
    memcpy(b + 25, chrom, 10);
    for (int i = 0; i < 8; ++i) {
        b[38 + i * 2] = 0x01;
        b[38 + i * 2 + 1] = 0x01;
    }
    write_edid_dtd(b + 54, 14850, 1920, 280, 1080, 45, 88, 44, 4, 5, 509, 286);

    /* Monitor name descriptor 0xFC: "Media Stick\n " */
    b[72] = 0;
    b[73] = 0;
    b[74] = 0;
    b[75] = 0xFC;
    b[76] = 0;
    static const char name_desc[13] = "Media Stick\n ";
    memcpy(b + 77, name_desc, 13);

    /* Range limits descriptor 0xFD */
    static const uint8_t range[18] = {
        0, 0, 0, 0xFD, 0, 50, 75, 30, 85, 15, 0, 0x0A, ' ', ' ', ' ', ' ', ' ', ' '
    };
    memcpy(b + 90, range, 18);

    /* Dummy descriptor 0x10 */
    b[108] = 0;
    b[109] = 0;
    b[110] = 0;
    b[111] = 0x10;
    b[112] = 0;

    unsigned sum = 0;
    for (int i = 0; i < 127; ++i) {
        sum += b[i];
    }
    b[127] = (uint8_t)((256u - (sum & 0xFFu)) & 0xFFu);
}

int tvos_miracast_format_edid_wfd(
    const uint8_t *edid,
    size_t edid_len,
    char *out_str,
    size_t out_cap
) {
    if (!edid || !out_str || edid_len == 0 || (edid_len % 128u) != 0) {
        return -1;
    }
    size_t blocks = edid_len / 128u;
    size_t needed = 5u + edid_len * 2u + 1u;
    if (out_cap < needed) {
        return -1;
    }
    int n = snprintf(out_str, out_cap, "%04zx ", blocks);
    if (n < 0) {
        return -1;
    }
    size_t pos = (size_t)n;
    static const char hex[] = "0123456789abcdef";
    for (size_t i = 0; i < edid_len; ++i) {
        out_str[pos++] = hex[(edid[i] >> 4) & 0x0Fu];
        out_str[pos++] = hex[edid[i] & 0x0Fu];
    }
    out_str[pos] = '\0';
    return (int)pos;
}

/* --- Wi-Fi Display RtspSink M1-M7 --- */

static int wfd_ci_eq(const char *a, const char *b) {
    while (*a && *b) {
        if (tolower((unsigned char)*a) != tolower((unsigned char)*b)) {
            return 0;
        }
        ++a;
        ++b;
    }
    return *a == '\0' && *b == '\0';
}

static void wfd_trim_copy(char *dst, size_t cap, const char *src, size_t len) {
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

static int wfd_find_head_end(const uint8_t *data, size_t len, size_t *hdr_end, size_t *body_start) {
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

static void wfd_send_rtsp(
    tvos_wfd_rtsp_sink_t *sink,
    const char *start_line,
    const char *extra_headers,
    const char *body
) {
    if (!sink->send_cb) {
        return;
    }
    size_t body_len = body ? strlen(body) : 0;
    char body_hdr[128];
    if (body_len > 0) {
        snprintf(body_hdr, sizeof(body_hdr),
                 "Content-Type: text/parameters\r\nContent-Length: %zu\r\n", body_len);
    } else {
        body_hdr[0] = '\0';
    }
    size_t cap = 512 + (extra_headers ? strlen(extra_headers) : 0) + body_len;
    char *msg = (char *)malloc(cap);
    if (!msg) {
        return;
    }
    int n = snprintf(msg, cap, "%s\r\n%s%s\r\n%s",
                     start_line,
                     extra_headers ? extra_headers : "",
                     body_hdr,
                     body ? body : "");
    if (n > 0) {
        sink->send_cb((const uint8_t *)msg, (size_t)n, sink->user_data);
    }
    free(msg);
}

static void wfd_reply(
    tvos_wfd_rtsp_sink_t *sink,
    const char *cseq,
    const char *status,
    const char *extra_headers,
    const char *body
) {
    char start[96];
    char hdr[512];
    snprintf(start, sizeof(start), "RTSP/1.0 %s", status);
    snprintf(hdr, sizeof(hdr), "CSeq: %s\r\n%s", cseq, extra_headers ? extra_headers : "");
    wfd_send_rtsp(sink, start, hdr, body);
}

static void wfd_ask(
    tvos_wfd_rtsp_sink_t *sink,
    const char *method,
    const char *uri,
    const char *extra_headers,
    const char *body
) {
    sink->cseq += 1;
    if (sink->pending_count < 16) {
        size_t idx = sink->pending_count++;
        snprintf(sink->pending_methods[idx], sizeof(sink->pending_methods[idx]), "%s", method);
        sink->pending_cseqs[idx] = sink->cseq;
    }
    char start[320];
    char hdr[512];
    snprintf(start, sizeof(start), "%s %s RTSP/1.0", method, uri);
    snprintf(hdr, sizeof(hdr), "CSeq: %u\r\n%s", (unsigned)sink->cseq, extra_headers ? extra_headers : "");
    wfd_send_rtsp(sink, start, hdr, body);
}

static void wfd_end(tvos_wfd_rtsp_sink_t *sink, const char *reason) {
    if (!sink->ended) {
        sink->ended = 1;
        snprintf(sink->end_reason, sizeof(sink->end_reason), "%s", reason);
    }
}

static void wfd_build_m3_body(tvos_wfd_rtsp_sink_t *sink, const char *req_body, char *out, size_t cap) {
    out[0] = '\0';
    size_t pos = 0;
    uint8_t edid[128];
    char edid_str[300];
    tvos_miracast_build_edid_1080p60(edid);
    tvos_miracast_format_edid_wfd(edid, sizeof(edid), edid_str, sizeof(edid_str));

    const char *p = req_body;
    while (p && *p) {
        const char *nl = strchr(p, '\n');
        size_t line_len = nl ? (size_t)(nl - p) : strlen(p);
        char name[128];
        const char *colon = (const char *)memchr(p, ':', line_len);
        size_t name_len = colon ? (size_t)(colon - p) : line_len;
        wfd_trim_copy(name, sizeof(name), p, name_len);
        if (name[0] != '\0') {
            char val[320];
            if (strcmp(name, "wfd_client_rtp_ports") == 0) {
                snprintf(val, sizeof(val), "RTP/AVP/UDP;unicast %u 0 mode=play", (unsigned)sink->rtp_port);
            } else if (strcmp(name, "wfd_display_edid") == 0) {
                snprintf(val, sizeof(val), "%s", edid_str);
            } else if (strcmp(name, "wfd_video_formats") == 0) {
                if (sink->fps30) {
                    snprintf(val, sizeof(val), "38 00 01 10 000000ab 00000000 00000000 06 0000 0000 00 none none");
                } else {
                    snprintf(val, sizeof(val), "40 00 01 10 000001eb 00000000 00000000 06 0000 0000 00 none none");
                }
            } else if (strcmp(name, "wfd_audio_codecs") == 0) {
                snprintf(val, sizeof(val), "AAC 00000001 00");
            } else if (strcmp(name, "wfd_connector_type") == 0) {
                snprintf(val, sizeof(val), "05");
            } else if (strcmp(name, "wfd_idr_request_capability") == 0) {
                snprintf(val, sizeof(val), "1");
            } else if (strcmp(name, "microsoft_latency_management_capability") == 0 ||
                       strcmp(name, "microsoft_format_change_capability") == 0) {
                snprintf(val, sizeof(val), "supported");
            } else if (strcmp(name, "microsoft_max_bitrate") == 0) {
                snprintf(val, sizeof(val), "%u", (unsigned)sink->max_bitrate);
            } else if (strcmp(name, "microsoft_video_formats") == 0) {
                snprintf(val, sizeof(val), "000000000000");
            } else {
                snprintf(val, sizeof(val), "none");
            }
            int n = snprintf(out + pos, cap - pos, "%s: %s\r\n", name, val);
            if (n > 0 && pos + (size_t)n < cap) {
                pos += (size_t)n;
            }
        }
        if (!nl) {
            break;
        }
        p = nl + 1;
    }
}

void tvos_wfd_rtsp_sink_init(
    tvos_wfd_rtsp_sink_t *sink,
    uint16_t rtp_port,
    tvos_wfd_send_cb send_cb,
    tvos_wfd_event_cb before_play_cb,
    tvos_wfd_event_cb on_playing_cb,
    void *user_data
) {
    memset(sink, 0, sizeof(*sink));
    sink->rtp_port = rtp_port;
    sink->max_bitrate = TVOS_MIRACAST_MAX_BITRATE;
    sink->timeout_secs = 60;
    snprintf(sink->url, sizeof(sink->url), "rtsp://localhost/wfd1.0");
    sink->send_cb = send_cb;
    sink->before_play_cb = before_play_cb;
    sink->on_playing_cb = on_playing_cb;
    sink->user_data = user_data;
}

void tvos_wfd_rtsp_sink_reset(tvos_wfd_rtsp_sink_t *sink) {
    if (!sink) {
        return;
    }
    sink->cseq = 0;
    sink->sent_m2 = 0;
    sink->playing = 0;
    sink->ended = 0;
    sink->end_reason[0] = '\0';
    snprintf(sink->url, sizeof(sink->url), "rtsp://localhost/wfd1.0");
    sink->video_format[0] = '\0';
    sink->audio_codec[0] = '\0';
    sink->session[0] = '\0';
    sink->timeout_secs = 60;
    sink->idr_count = 0;
    sink->pending_count = 0;
    memset(sink->pending_methods, 0, sizeof(sink->pending_methods));
    memset(sink->pending_cseqs, 0, sizeof(sink->pending_cseqs));
    sink->rx_len = 0;
}

void tvos_wfd_rtsp_sink_destroy(tvos_wfd_rtsp_sink_t *sink) {
    if (!sink) {
        return;
    }
    free(sink->rx_buf);
    memset(sink, 0, sizeof(*sink));
}

void tvos_wfd_rtsp_sink_request_idr(tvos_wfd_rtsp_sink_t *sink) {
    if (!sink) {
        return;
    }
    sink->idr_count += 1;
    wfd_ask(sink, "SET_PARAMETER", "rtsp://localhost/wfd1.0", NULL, "wfd_idr_request\r\n");
}

void tvos_wfd_rtsp_sink_teardown(tvos_wfd_rtsp_sink_t *sink) {
    if (!sink || sink->session[0] == '\0') {
        return;
    }
    char hdr[96];
    snprintf(hdr, sizeof(hdr), "Session: %s\r\n", sink->session);
    wfd_ask(sink, "TEARDOWN", sink->url, hdr, "");
}

static void wfd_handle_message(
    tvos_wfd_rtsp_sink_t *sink,
    const char *start_line,
    const char *cseq,
    const char *session_hdr,
    const char *body
) {
    if (strncmp(start_line, "RTSP/", 5) == 0) {
        int status = 0;
        const char *sp = strchr(start_line, ' ');
        if (sp) {
            status = atoi(sp + 1);
        }
        uint32_t cseq_num = (uint32_t)strtoul(cseq, NULL, 10);
        char method[24];
        method[0] = '\0';
        for (size_t i = 0; i < sink->pending_count; ++i) {
            if (sink->pending_cseqs[i] == cseq_num) {
                snprintf(method, sizeof(method), "%s", sink->pending_methods[i]);
                for (size_t j = i + 1; j < sink->pending_count; ++j) {
                    sink->pending_cseqs[j - 1] = sink->pending_cseqs[j];
                    memcpy(sink->pending_methods[j - 1], sink->pending_methods[j], 24);
                }
                sink->pending_count -= 1;
                break;
            }
        }
        if (strcmp(method, "SETUP") == 0 && status == 200) {
            if (session_hdr && session_hdr[0]) {
                const char *semi = strchr(session_hdr, ';');
                size_t slen = semi ? (size_t)(semi - session_hdr) : strlen(session_hdr);
                wfd_trim_copy(sink->session, sizeof(sink->session), session_hdr, slen);
                const char *to = strstr(session_hdr, "timeout=");
                if (to) {
                    uint32_t t = (uint32_t)strtoul(to + 8, NULL, 10);
                    if (t > 0) {
                        sink->timeout_secs = t;
                    }
                }
            }
            if (sink->before_play_cb && sink->before_play_cb(sink->user_data) != 0) {
                wfd_end(sink, "before_play failed");
                return;
            }
            char hdr[96];
            snprintf(hdr, sizeof(hdr), "Session: %s\r\n", sink->session);
            wfd_ask(sink, "PLAY", sink->url, hdr, "");
        } else if (strcmp(method, "PLAY") == 0 && status == 200) {
            sink->playing = 1;
            if (sink->on_playing_cb) {
                sink->on_playing_cb(sink->user_data);
            }
        } else if ((strcmp(method, "SETUP") == 0 || strcmp(method, "PLAY") == 0) && status != 200) {
            char reason[64];
            snprintf(reason, sizeof(reason), "%s answered %d", method, status);
            wfd_end(sink, reason);
        }
        return;
    }

    char method[32];
    method[0] = '\0';
    const char *sp = strchr(start_line, ' ');
    size_t mlen = sp ? (size_t)(sp - start_line) : strlen(start_line);
    wfd_trim_copy(method, sizeof(method), start_line, mlen);

    if (strcmp(method, "OPTIONS") == 0) {
        wfd_reply(sink, cseq, "200 OK",
                  "Public: org.wfa.wfd1.0, GET_PARAMETER, SET_PARAMETER\r\n", "");
        if (!sink->sent_m2) {
            sink->sent_m2 = 1;
            wfd_ask(sink, "OPTIONS", "*", "Require: org.wfa.wfd1.0\r\n", "");
        }
    } else if (strcmp(method, "GET_PARAMETER") == 0) {
        char m3_out[2048];
        wfd_build_m3_body(sink, body, m3_out, sizeof(m3_out));
        wfd_reply(sink, cseq, "200 OK", NULL, m3_out);
    } else if (strcmp(method, "SET_PARAMETER") == 0) {
        wfd_reply(sink, cseq, "200 OK", NULL, "");
        char trigger[32];
        trigger[0] = '\0';
        const char *p = body;
        while (p && *p) {
            const char *nl = strchr(p, '\n');
            size_t llen = nl ? (size_t)(nl - p) : strlen(p);
            const char *col = (const char *)memchr(p, ':', llen);
            if (col) {
                char k[64];
                char v[256];
                wfd_trim_copy(k, sizeof(k), p, (size_t)(col - p));
                wfd_trim_copy(v, sizeof(v), col + 1, llen - (size_t)(col + 1 - p));
                if (wfd_ci_eq(k, "wfd_presentation_url")) {
                    const char *vsp = strchr(v, ' ');
                    size_t ulen = vsp ? (size_t)(vsp - v) : strlen(v);
                    wfd_trim_copy(sink->url, sizeof(sink->url), v, ulen);
                } else if (wfd_ci_eq(k, "wfd_video_formats")) {
                    wfd_trim_copy(sink->video_format, sizeof(sink->video_format), v, strlen(v));
                } else if (wfd_ci_eq(k, "wfd_audio_codecs")) {
                    wfd_trim_copy(sink->audio_codec, sizeof(sink->audio_codec), v, strlen(v));
                } else if (wfd_ci_eq(k, "wfd_trigger_method")) {
                    wfd_trim_copy(trigger, sizeof(trigger), v, strlen(v));
                }
            }
            if (!nl) {
                break;
            }
            p = nl + 1;
        }
        if (wfd_ci_eq(trigger, "SETUP")) {
            char hdr[96];
            snprintf(hdr, sizeof(hdr), "Transport: RTP/AVP/UDP;unicast;client_port=%u\r\n",
                     (unsigned)sink->rtp_port);
            wfd_ask(sink, "SETUP", sink->url, hdr, "");
        } else if (wfd_ci_eq(trigger, "PLAY")) {
            char hdr[96];
            snprintf(hdr, sizeof(hdr), "Session: %s\r\n", sink->session);
            wfd_ask(sink, "PLAY", sink->url, hdr, "");
        } else if (wfd_ci_eq(trigger, "PAUSE")) {
            char hdr[96];
            snprintf(hdr, sizeof(hdr), "Session: %s\r\n", sink->session);
            wfd_ask(sink, "PAUSE", sink->url, hdr, "");
        } else if (wfd_ci_eq(trigger, "TEARDOWN")) {
            tvos_wfd_rtsp_sink_teardown(sink);
            wfd_end(sink, "source asked for teardown");
        }
    } else if (strcmp(method, "TEARDOWN") == 0) {
        wfd_reply(sink, cseq, "200 OK", NULL, "");
        wfd_end(sink, "source tore down");
    } else {
        wfd_reply(sink, cseq, "501 Not Implemented", NULL, "");
    }
}

static int wfd_parse_content_length(const char *val, size_t vlen, size_t *out_len) {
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
        if (acc > (TVOS_WFD_MAX_CONTENT_LENGTH - digit) / 10u) {
            return -1;
        }
        acc = acc * 10u + digit;
    }
    *out_len = acc;
    return 0;
}

int tvos_wfd_rtsp_sink_feed(tvos_wfd_rtsp_sink_t *sink, const uint8_t *data, size_t len) {
    if (!sink || (!data && len > 0)) {
        return -1;
    }
    if (len > 0) {
        if (len > SIZE_MAX - sink->rx_len) {
            return -1;
        }
        if (grow_buf(&sink->rx_buf, &sink->rx_cap, sink->rx_len + len) != 0) {
            return -1;
        }
        memcpy(sink->rx_buf + sink->rx_len, data, len);
        sink->rx_len += len;
    }

    int handled = 0;
    while (!sink->ended) {
        size_t hdr_end = 0;
        size_t body_start = 0;
        if (!wfd_find_head_end(sink->rx_buf, sink->rx_len, &hdr_end, &body_start)) {
            break;
        }
        char start_line[256];
        char cseq[32];
        char session_hdr[96];
        start_line[0] = '\0';
        strcpy(cseq, "0");
        session_hdr[0] = '\0';
        size_t content_length = 0;

        const char *hdr = (const char *)sink->rx_buf;
        size_t line_start = 0;
        int first = 1;
        while (line_start <= hdr_end) {
            size_t line_end = line_start;
            while (line_end < hdr_end && hdr[line_end] != '\n') {
                ++line_end;
            }
            size_t clean_end = line_end;
            if (clean_end > line_start && hdr[clean_end - 1] == '\r') {
                --clean_end;
            }
            if (first) {
                first = 0;
                wfd_trim_copy(start_line, sizeof(start_line), hdr + line_start, clean_end - line_start);
            } else if (clean_end > line_start) {
                const char *col = (const char *)memchr(hdr + line_start, ':', clean_end - line_start);
                if (col) {
                    char k[48];
                    wfd_trim_copy(k, sizeof(k), hdr + line_start, (size_t)(col - (hdr + line_start)));
                    const char *v = col + 1;
                    size_t vlen = (size_t)((hdr + clean_end) - v);
                    if (wfd_ci_eq(k, "cseq")) {
                        wfd_trim_copy(cseq, sizeof(cseq), v, vlen);
                    } else if (wfd_ci_eq(k, "content-length")) {
                        if (wfd_parse_content_length(v, vlen, &content_length) != 0) {
                            sink->rx_len = 0;
                            return -1;
                        }
                    } else if (wfd_ci_eq(k, "session")) {
                        wfd_trim_copy(session_hdr, sizeof(session_hdr), v, vlen);
                    }
                }
            }
            if (line_end >= hdr_end) {
                break;
            }
            line_start = line_end + 1;
        }

        if (content_length > TVOS_WFD_MAX_CONTENT_LENGTH) {
            sink->rx_len = 0;
            return -1;
        }
        if (sink->rx_len < body_start || (sink->rx_len - body_start) < content_length) {
            break;
        }

        char *body = (char *)malloc(content_length + 1u);
        if (!body) {
            return -1;
        }
        if (content_length > 0) {
            memcpy(body, sink->rx_buf + body_start, content_length);
        }
        body[content_length] = '\0';

        size_t consumed = body_start + content_length;
        size_t rem = sink->rx_len - consumed;
        if (rem > 0) {
            memmove(sink->rx_buf, sink->rx_buf + consumed, rem);
        }
        sink->rx_len = rem;

        wfd_handle_message(sink, start_line, cseq, session_hdr, body);
        free(body);
        handled += 1;
    }
    return handled;
}

/* --- RTP parser & REORDER=3 sequence buffer --- */

int tvos_miracast_parse_rtp(
    const uint8_t *pkt,
    size_t pkt_len,
    uint16_t *out_seq,
    size_t *out_payload_off,
    size_t *out_payload_len
) {
    if (!pkt || pkt_len < 12) {
        return -1;
    }
    if ((pkt[0] >> 6) != 2) {
        return -1;
    }
    uint8_t pt = pkt[1] & 0x7Fu;
    if (pt != 33u && pt < 96u) {
        return -1;
    }
    size_t start = 12u + 4u * (size_t)(pkt[0] & 0x0Fu);
    size_t end = pkt_len;
    if (pkt[0] & 0x10u) {
        if (pkt_len < start + 4u) {
            return -1;
        }
        uint16_t ext_words = (uint16_t)((pkt[start + 2] << 8) | pkt[start + 3]);
        start += 4u + 4u * (size_t)ext_words;
    }
    if ((pkt[0] & 0x20u) && pkt_len > 12u) {
        uint8_t pad = pkt[pkt_len - 1];
        if (pad > end) {
            return -1;
        }
        end -= pad;
    }
    if (start > end) {
        return -1;
    }
    *out_seq = (uint16_t)((pkt[2] << 8) | pkt[3]);
    *out_payload_off = start;
    *out_payload_len = end - start;
    return 0;
}

void tvos_miracast_rtp_order_init(tvos_rtp_order_t *order) {
    memset(order, 0, sizeof(*order));
}

void tvos_miracast_rtp_order_reset(tvos_rtp_order_t *order) {
    memset(order, 0, sizeof(*order));
}

static void rtp_drain(tvos_rtp_order_t *order, tvos_rtp_emit_cb emit_cb, void *user_data) {
    order->expected = (uint16_t)(order->expected + 1u);
    for (;;) {
        int found = 0;
        for (size_t i = 0; i < TVOS_RTP_SLOT_CAP; ++i) {
            if (order->slots[i].occupied && order->slots[i].seq == order->expected) {
                if (emit_cb) {
                    emit_cb(order->slots[i].data, order->slots[i].len, user_data);
                }
                order->packets_out += 1;
                order->slots[i].occupied = 0;
                order->waiting_count -= 1;
                order->expected = (uint16_t)(order->expected + 1u);
                found = 1;
                break;
            }
        }
        if (!found) {
            break;
        }
    }
}

uint32_t tvos_miracast_rtp_order_push(
    tvos_rtp_order_t *order,
    uint16_t seq,
    const uint8_t *payload,
    size_t payload_len,
    tvos_rtp_emit_cb emit_cb,
    void *user_data
) {
    if (!order || (!payload && payload_len > 0) || payload_len > TVOS_RTP_MAX_PAYLOAD) {
        return 0;
    }
    order->packets_in += 1;

    if (!order->has_expected) {
        order->has_expected = 1;
        order->expected = seq;
    }

    uint16_t ahead = (uint16_t)(seq - order->expected);
    if (ahead >= 0x8000u) {
        return 0; /* Duplicate or from the past */
    }
    if (ahead > 1000u) {
        uint32_t lost = ahead;
        for (size_t i = 0; i < TVOS_RTP_SLOT_CAP; ++i) {
            order->slots[i].occupied = 0;
        }
        order->waiting_count = 0;
        order->expected = seq;
        if (emit_cb) {
            emit_cb(payload, payload_len, user_data);
        }
        order->packets_out += 1;
        rtp_drain(order, emit_cb, user_data);
        order->lost_total += lost;
        if (lost > 0) {
            order->idr_needed = 1;
        }
        return lost;
    }
    if (ahead == 0) {
        if (emit_cb) {
            emit_cb(payload, payload_len, user_data);
        }
        order->packets_out += 1;
        rtp_drain(order, emit_cb, user_data);
        return 0;
    }

    /* Insert into waiting slots if not already buffered */
    int already = 0;
    int free_idx = -1;
    for (size_t i = 0; i < TVOS_RTP_SLOT_CAP; ++i) {
        if (order->slots[i].occupied) {
            if (order->slots[i].seq == seq) {
                already = 1;
                break;
            }
        } else if (free_idx < 0) {
            free_idx = (int)i;
        }
    }
    if (!already && free_idx >= 0) {
        order->slots[free_idx].occupied = 1;
        order->slots[free_idx].seq = seq;
        if (payload_len > 0) {
            memcpy(order->slots[free_idx].data, payload, payload_len);
        }
        order->slots[free_idx].len = payload_len;
        order->waiting_count += 1;
    }

    uint32_t lost = 0;
    while (order->waiting_count > TVOS_MIRACAST_RTP_REORDER) {
        int nearest_idx = -1;
        uint16_t min_dist = 0xFFFFu;
        for (size_t i = 0; i < TVOS_RTP_SLOT_CAP; ++i) {
            if (order->slots[i].occupied) {
                uint16_t d = (uint16_t)(order->slots[i].seq - order->expected);
                if (nearest_idx < 0 || d < min_dist) {
                    min_dist = d;
                    nearest_idx = (int)i;
                }
            }
        }
        if (nearest_idx < 0) {
            break;
        }
        lost += min_dist;
        order->expected = order->slots[nearest_idx].seq;
        if (emit_cb) {
            emit_cb(order->slots[nearest_idx].data, order->slots[nearest_idx].len, user_data);
        }
        order->packets_out += 1;
        order->slots[nearest_idx].occupied = 0;
        order->waiting_count -= 1;
        rtp_drain(order, emit_cb, user_data);
    }

    if (lost > 0) {
        order->lost_total += lost;
        order->idr_needed = 1;
    }
    return lost;
}

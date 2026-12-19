#include <turbojpeg.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

static void downsample_rgba_box_or_bilinear(
    const uint8_t *src,
    int src_w,
    int src_h,
    uint8_t *dst,
    int dst_w,
    int dst_h,
    int flip_y
) {
    if (src_w == dst_w && src_h == dst_h && !flip_y) {
        memcpy(dst, src, (size_t)src_w * (size_t)src_h * 4u);
        return;
    }

    if (src_w >= dst_w && src_h >= dst_h && (src_w % dst_w == 0) && (src_h % dst_h == 0)) {
        int kx = src_w / dst_w;
        int ky = src_h / dst_h;
        int area = kx * ky;
        int half = area / 2;

        for (int dy = 0; dy < dst_h; dy++) {
            int sy_start = dy * ky;
            for (int dx = 0; dx < dst_w; dx++) {
                int sx_start = dx * kx;
                uint32_t sum_r = 0;
                uint32_t sum_g = 0;
                uint32_t sum_b = 0;
                uint32_t sum_a = 0;

                for (int oy = 0; oy < ky; oy++) {
                    int sy = sy_start + oy;
                    if (flip_y) {
                        sy = src_h - 1 - sy;
                    }
                    const uint8_t *row = src + ((size_t)sy * (size_t)src_w + (size_t)sx_start) * 4u;
                    for (int ox = 0; ox < kx; ox++) {
                        sum_r += row[ox * 4 + 0];
                        sum_g += row[ox * 4 + 1];
                        sum_b += row[ox * 4 + 2];
                        sum_a += row[ox * 4 + 3];
                    }
                }

                uint8_t *out = dst + ((size_t)dy * (size_t)dst_w + (size_t)dx) * 4u;
                out[0] = (uint8_t)((sum_r + (uint32_t)half) / (uint32_t)area);
                out[1] = (uint8_t)((sum_g + (uint32_t)half) / (uint32_t)area);
                out[2] = (uint8_t)((sum_b + (uint32_t)half) / (uint32_t)area);
                out[3] = (uint8_t)((sum_a + (uint32_t)half) / (uint32_t)area);
            }
        }
        return;
    }

    /* General bilinear filter */
    float scale_x = (float)src_w / (float)dst_w;
    float scale_y = (float)src_h / (float)dst_h;
    for (int dy = 0; dy < dst_h; dy++) {
        float fy = ((float)dy + 0.5f) * scale_y - 0.5f;
        if (fy < 0.0f) fy = 0.0f;
        if (fy > (float)(src_h - 1)) fy = (float)(src_h - 1);
        int y0 = (int)fy;
        int y1 = (y0 + 1 < src_h) ? (y0 + 1) : y0;
        float wy = fy - (float)y0;

        int sy0 = flip_y ? (src_h - 1 - y0) : y0;
        int sy1 = flip_y ? (src_h - 1 - y1) : y1;

        for (int dx = 0; dx < dst_w; dx++) {
            float fx = ((float)dx + 0.5f) * scale_x - 0.5f;
            if (fx < 0.0f) fx = 0.0f;
            if (fx > (float)(src_w - 1)) fx = (float)(src_w - 1);
            int x0 = (int)fx;
            int x1 = (x0 + 1 < src_w) ? (x0 + 1) : x0;
            float wx = fx - (float)x0;

            const uint8_t *p00 = src + ((size_t)sy0 * (size_t)src_w + (size_t)x0) * 4u;
            const uint8_t *p10 = src + ((size_t)sy0 * (size_t)src_w + (size_t)x1) * 4u;
            const uint8_t *p01 = src + ((size_t)sy1 * (size_t)src_w + (size_t)x0) * 4u;
            const uint8_t *p11 = src + ((size_t)sy1 * (size_t)src_w + (size_t)x1) * 4u;

            uint8_t *out = dst + ((size_t)dy * (size_t)dst_w + (size_t)dx) * 4u;
            for (int c = 0; c < 4; c++) {
                float top = (float)p00[c] * (1.0f - wx) + (float)p10[c] * wx;
                float bot = (float)p01[c] * (1.0f - wx) + (float)p11[c] * wx;
                float val = top * (1.0f - wy) + bot * wy + 0.5f;
                if (val < 0.0f) val = 0.0f;
                if (val > 255.0f) val = 255.0f;
                out[c] = (uint8_t)val;
            }
        }
    }
}

int tvos_rgba_downsample_and_encode_jpeg(
    const uint8_t *src_rgba,
    int src_w,
    int src_h,
    int dst_w,
    int dst_h,
    int flip_y,
    int quality,
    uint8_t **out_jpeg,
    unsigned long *out_size
) {
    if (!src_rgba || src_w <= 0 || src_h <= 0 || dst_w <= 0 || dst_h <= 0 || !out_jpeg || !out_size) {
        return -1;
    }
    *out_jpeg = NULL;
    *out_size = 0;

    if (quality < 1) quality = 1;
    if (quality > 100) quality = 100;

    size_t dst_bytes = (size_t)dst_w * (size_t)dst_h * 4u;
    uint8_t *dst_rgba = (uint8_t *)malloc(dst_bytes);
    if (!dst_rgba) {
        return -2;
    }

    downsample_rgba_box_or_bilinear(src_rgba, src_w, src_h, dst_rgba, dst_w, dst_h, flip_y);

    tjhandle tj = tjInitCompress();
    if (!tj) {
        free(dst_rgba);
        return -3;
    }

    int rc = tjCompress2(
        tj,
        dst_rgba,
        dst_w,
        dst_w * 4,
        dst_h,
        TJPF_RGBA,
        out_jpeg,
        out_size,
        TJSAMP_420,
        quality,
        TJFLAG_FASTDCT
    );

    tjDestroy(tj);
    free(dst_rgba);

    if (rc != 0 || !*out_jpeg || *out_size == 0) {
        if (*out_jpeg) {
            tjFree(*out_jpeg);
            *out_jpeg = NULL;
        }
        *out_size = 0;
        return -4;
    }

    return 0;
}

void tvos_jpeg_free(uint8_t *buf) {
    if (buf) {
        tjFree(buf);
    }
}

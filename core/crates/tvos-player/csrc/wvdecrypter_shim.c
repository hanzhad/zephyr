#include <dlfcn.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define TVOS_WV_MODE_WIDEVINE_DLOPEN 1
#define TVOS_WV_MODE_TEST_CLEARKEY_XOR 2

#define TVOS_WV_OK 0
#define TVOS_WV_ERR_INVALID_ARG -1
#define TVOS_WV_ERR_CDM_NOT_FOUND -2
#define TVOS_WV_ERR_CDM_SYMBOL_MISSING -3
#define TVOS_WV_ERR_INVALID_KEY -4
#define TVOS_WV_ERR_INVALID_IV -5
#define TVOS_WV_ERR_KEY_NOT_SET -6
#define TVOS_WV_ERR_INVALID_BUFFER -7
#define TVOS_WV_ERR_DECRYPT_FAILED -8
#define TVOS_WV_ERR_NO_SESSION -9
#define TVOS_WV_ERR_LICENSE_REQUIRED -10
#define TVOS_WV_ERR_INVALID_SUBSAMPLE -11
#define TVOS_WV_ERR_CALLBACK_MISSING -12

#define TVOS_WV_KEY_LEN 16u

typedef struct TvosWvSubsample { uint32_t clear_bytes; uint32_t cipher_bytes; } TvosWvSubsample;

typedef int (*TvosWvDecryptCb)(
    void *user_data, const uint8_t *key_id, size_t key_id_len, const uint8_t *iv, size_t iv_len,
    const uint8_t *in_buf, size_t in_len, const TvosWvSubsample *subsamples, size_t subsample_count,
    uint8_t *out_buf, size_t out_cap, size_t *out_written, char *err_buf, size_t err_cap
);
typedef void (*TvosWvDestroyCb)(void *user_data);

typedef struct TvosWvContext {
    int mode;
    void *dl_handle;
    void *create_cdm_fn;
    TvosWvDecryptCb decrypt_cb;
    TvosWvDestroyCb destroy_cb;
    void *cb_user_data;
    int has_session;
    int has_license;
    uint8_t key[TVOS_WV_KEY_LEN];
    int has_key;
    uint8_t iv[TVOS_WV_KEY_LEN];
    size_t iv_len;
    int has_iv;
    char last_error[256];
} TvosWvContext;

static void set_err(TvosWvContext *ctx, const char *msg) {
    if (!ctx) {
        return;
    }
    if (!msg) {
        ctx->last_error[0] = '\0';
        return;
    }
    snprintf(ctx->last_error, sizeof(ctx->last_error), "%s", msg);
}

TvosWvContext *tvos_wv_open_widevine(const char *cdm_path, int *out_err) {
    if (!cdm_path || cdm_path[0] == '\0') {
        if (out_err) {
            *out_err = TVOS_WV_ERR_INVALID_ARG;
        }
        return NULL;
    }

    dlerror();
    void *handle = dlopen(cdm_path, RTLD_NOW | RTLD_LOCAL);
    if (!handle) {
        if (out_err) {
            *out_err = TVOS_WV_ERR_CDM_NOT_FOUND;
        }
        return NULL;
    }

    void *sym = dlsym(handle, "CreateCdmInstance");
    if (!sym) {
        sym = dlsym(handle, "InitializeCdmModule_4");
    }
    if (!sym) {
        dlclose(handle);
        if (out_err) {
            *out_err = TVOS_WV_ERR_CDM_SYMBOL_MISSING;
        }
        return NULL;
    }

    TvosWvContext *ctx = (TvosWvContext *)calloc(1u, sizeof(TvosWvContext));
    if (!ctx) {
        dlclose(handle);
        if (out_err) {
            *out_err = TVOS_WV_ERR_DECRYPT_FAILED;
        }
        return NULL;
    }

    ctx->mode = TVOS_WV_MODE_WIDEVINE_DLOPEN;
    ctx->dl_handle = handle;
    ctx->create_cdm_fn = sym;
    if (out_err) {
        *out_err = TVOS_WV_OK;
    }
    return ctx;
}

TvosWvContext *tvos_wv_open_test(void) {
    TvosWvContext *ctx = (TvosWvContext *)calloc(1u, sizeof(TvosWvContext));
    if (!ctx) {
        return NULL;
    }
    ctx->mode = TVOS_WV_MODE_TEST_CLEARKEY_XOR;
    return ctx;
}

int tvos_wv_set_key(
    TvosWvContext *ctx,
    const uint8_t *key,
    size_t key_len,
    const uint8_t *iv,
    size_t iv_len
) {
    if (!ctx) {
        return TVOS_WV_ERR_INVALID_ARG;
    }
    if (!key || key_len != TVOS_WV_KEY_LEN) {
        set_err(ctx, "key must be exactly 16 bytes");
        return TVOS_WV_ERR_INVALID_KEY;
    }

    uint8_t or_acc = 0u;
    for (size_t i = 0; i < TVOS_WV_KEY_LEN; i++) {
        or_acc |= key[i];
    }
    if (or_acc == 0u) {
        set_err(ctx, "all-zero decryption key is rejected");
        return TVOS_WV_ERR_INVALID_KEY;
    }

    if (!iv || (iv_len != 8u && iv_len != 16u)) {
        set_err(ctx, "IV must be 8 or 16 bytes");
        return TVOS_WV_ERR_INVALID_IV;
    }

    memcpy(ctx->key, key, TVOS_WV_KEY_LEN);
    memset(ctx->iv, 0, sizeof(ctx->iv));
    memcpy(ctx->iv, iv, iv_len);
    ctx->iv_len = iv_len;
    ctx->has_key = 1;
    ctx->has_iv = 1;
    set_err(ctx, NULL);
    return TVOS_WV_OK;
}

int tvos_wv_set_cdm_callbacks(TvosWvContext *ctx, TvosWvDecryptCb decrypt_cb, TvosWvDestroyCb destroy_cb, void *user_data) {
    if (!ctx) return TVOS_WV_ERR_INVALID_ARG;
    if (ctx->destroy_cb && ctx->cb_user_data && ctx->cb_user_data != user_data) ctx->destroy_cb(ctx->cb_user_data);
    ctx->decrypt_cb = decrypt_cb;
    ctx->destroy_cb = destroy_cb;
    ctx->cb_user_data = user_data;
    set_err(ctx, NULL);
    return TVOS_WV_OK;
}

int tvos_wv_set_session_state(TvosWvContext *ctx, int has_session, int has_license) {
    if (!ctx) return TVOS_WV_ERR_INVALID_ARG;
    ctx->has_session = has_session ? 1 : 0;
    ctx->has_license = (has_session && has_license) ? 1 : 0;
    set_err(ctx, NULL);
    return TVOS_WV_OK;
}

static int validate_subsamples(TvosWvContext *ctx, size_t in_len, const TvosWvSubsample *subs, size_t count) {
    if (count == 0u) return TVOS_WV_OK;
    if (!subs) { set_err(ctx, "null subsample array"); return TVOS_WV_ERR_INVALID_SUBSAMPLE; }
    size_t total = 0u;
    for (size_t i = 0; i < count; i++) {
        size_t cl = (size_t)subs[i].clear_bytes, ci = (size_t)subs[i].cipher_bytes;
        if (cl > in_len - total || ci > in_len - total - cl) {
            set_err(ctx, "subsample byte sum exceeds input length");
            return TVOS_WV_ERR_INVALID_SUBSAMPLE;
        }
        total += cl + ci;
    }
    if (total != in_len) {
        set_err(ctx, "subsample byte sum does not equal input length");
        return TVOS_WV_ERR_INVALID_SUBSAMPLE;
    }
    return TVOS_WV_OK;
}

static void xor_bytes(const TvosWvContext *ctx, const uint8_t *iv, size_t iv_len, const uint8_t *in_b, uint8_t *out_b, size_t len, size_t *ci) {
    for (size_t j = 0; j < len; j++, (*ci)++) {
        uint8_t mix = (uint8_t)((((*ci) * 131u) ^ ((*ci) >> 4)) & 0xffu);
        out_b[j] = (uint8_t)(in_b[j] ^ ctx->key[(*ci) % TVOS_WV_KEY_LEN] ^ iv[(*ci) % iv_len] ^ mix);
    }
}

int tvos_wv_decrypt_cenc(
    TvosWvContext *ctx, const uint8_t *key_id, size_t key_id_len, const uint8_t *iv, size_t iv_len,
    const uint8_t *in_buf, size_t in_len, const TvosWvSubsample *subsamples, size_t subsample_count,
    uint8_t *out_buf, size_t out_cap, size_t *out_written
) {
    if (!ctx) return TVOS_WV_ERR_INVALID_ARG;
    if (!in_buf || !out_buf || in_len == 0u || out_cap < in_len) {
        set_err(ctx, "invalid decrypt buffer or output capacity");
        return TVOS_WV_ERR_INVALID_BUFFER;
    }
    int sub_rc = validate_subsamples(ctx, in_len, subsamples, subsample_count);
    if (sub_rc != TVOS_WV_OK) return sub_rc;

    if (ctx->mode == TVOS_WV_MODE_TEST_CLEARKEY_XOR) {
        if (!ctx->has_key || !ctx->has_iv) {
            set_err(ctx, "decryption key and IV must be configured before decrypt");
            return TVOS_WV_ERR_KEY_NOT_SET;
        }
        const uint8_t *eff_iv = (iv && iv_len > 0u) ? iv : ctx->iv;
        size_t eff_iv_len = (iv && iv_len > 0u) ? iv_len : ctx->iv_len;
        if (eff_iv_len != 8u && eff_iv_len != 16u) {
            set_err(ctx, "IV must be 8 or 16 bytes");
            return TVOS_WV_ERR_INVALID_IV;
        }
        size_t ci = 0u;
        if (subsample_count == 0u) {
            xor_bytes(ctx, eff_iv, eff_iv_len, in_buf, out_buf, in_len, &ci);
        } else {
            size_t pos = 0u;
            for (size_t s = 0; s < subsample_count; s++) {
                size_t cl = (size_t)subsamples[s].clear_bytes, cn = (size_t)subsamples[s].cipher_bytes;
                if (cl > 0u) { memcpy(out_buf + pos, in_buf + pos, cl); pos += cl; }
                xor_bytes(ctx, eff_iv, eff_iv_len, in_buf + pos, out_buf + pos, cn, &ci);
                pos += cn;
            }
        }
        if (out_written) *out_written = in_len;
        set_err(ctx, NULL);
        return TVOS_WV_OK;
    }

    if (ctx->mode == TVOS_WV_MODE_WIDEVINE_DLOPEN) {
        if (!ctx->create_cdm_fn) { set_err(ctx, "Widevine CDM symbol missing"); return TVOS_WV_ERR_CDM_SYMBOL_MISSING; }
        if (!ctx->has_session) { set_err(ctx, "Widevine CDM session not created"); return TVOS_WV_ERR_NO_SESSION; }
        if (!ctx->has_license) { set_err(ctx, "Widevine CDM license not updated"); return TVOS_WV_ERR_LICENSE_REQUIRED; }
        if (!ctx->decrypt_cb) { set_err(ctx, "Widevine CDM decrypt callback not bound"); return TVOS_WV_ERR_CALLBACK_MISSING; }
        set_err(ctx, NULL);
        return ctx->decrypt_cb(
            ctx->cb_user_data, key_id, key_id_len, iv, iv_len, in_buf, in_len,
            subsamples, subsample_count, out_buf, out_cap, out_written, ctx->last_error, sizeof(ctx->last_error)
        );
    }

    set_err(ctx, "unsupported decrypt context mode");
    return TVOS_WV_ERR_DECRYPT_FAILED;
}

int tvos_wv_decrypt(TvosWvContext *ctx, const uint8_t *in_buf, size_t in_len, uint8_t *out_buf, size_t out_cap, size_t *out_written) {
    if (!ctx) return TVOS_WV_ERR_INVALID_ARG;
    if (ctx->mode == TVOS_WV_MODE_TEST_CLEARKEY_XOR && (!ctx->has_key || !ctx->has_iv)) {
        set_err(ctx, "decryption key and IV must be configured before decrypt");
        return TVOS_WV_ERR_KEY_NOT_SET;
    }
    return tvos_wv_decrypt_cenc(
        ctx, ctx->has_key ? ctx->key : NULL, ctx->has_key ? TVOS_WV_KEY_LEN : 0u,
        ctx->has_iv ? ctx->iv : NULL, ctx->has_iv ? ctx->iv_len : 0u,
        in_buf, in_len, NULL, 0u, out_buf, out_cap, out_written
    );
}

int tvos_wv_has_cdm(const TvosWvContext *ctx) {
    if (!ctx) {
        return 0;
    }
    return (ctx->dl_handle != NULL && ctx->create_cdm_fn != NULL) ? 1 : 0;
}

const char *tvos_wv_last_error(const TvosWvContext *ctx) {
    if (!ctx) {
        return "null decrypt context";
    }
    return ctx->last_error;
}

void tvos_wv_destroy(TvosWvContext *ctx) {
    if (!ctx) {
        return;
    }
    if (ctx->destroy_cb) {
        ctx->destroy_cb(ctx->cb_user_data);
        ctx->destroy_cb = NULL;
        ctx->decrypt_cb = NULL;
        ctx->cb_user_data = NULL;
    }
    if (ctx->dl_handle) {
        dlclose(ctx->dl_handle);
        ctx->dl_handle = NULL;
    }
    memset(ctx->key, 0, sizeof(ctx->key));
    memset(ctx->iv, 0, sizeof(ctx->iv));
    free(ctx);
}

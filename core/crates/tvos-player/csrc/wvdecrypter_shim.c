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

#define TVOS_WV_KEY_LEN 16u

typedef struct TvosWvContext {
    int mode;
    void *dl_handle;
    void *create_cdm_fn;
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

int tvos_wv_decrypt(
    TvosWvContext *ctx,
    const uint8_t *in_buf,
    size_t in_len,
    uint8_t *out_buf,
    size_t out_cap,
    size_t *out_written
) {
    if (!ctx) {
        return TVOS_WV_ERR_INVALID_ARG;
    }
    if (!ctx->has_key || !ctx->has_iv) {
        set_err(ctx, "decryption key and IV must be configured before decrypt");
        return TVOS_WV_ERR_KEY_NOT_SET;
    }
    if (!in_buf || !out_buf || in_len == 0u || out_cap < in_len) {
        set_err(ctx, "invalid decrypt buffer or output capacity");
        return TVOS_WV_ERR_INVALID_BUFFER;
    }

    if (ctx->mode == TVOS_WV_MODE_TEST_CLEARKEY_XOR) {
        for (size_t i = 0; i < in_len; i++) {
            uint8_t k = ctx->key[i % TVOS_WV_KEY_LEN];
            uint8_t v = ctx->iv[i % ctx->iv_len];
            uint8_t mix = (uint8_t)(((i * 131u) ^ (i >> 4)) & 0xffu);
            out_buf[i] = (uint8_t)(in_buf[i] ^ k ^ v ^ mix);
        }
        if (out_written) {
            *out_written = in_len;
        }
        set_err(ctx, NULL);
        return TVOS_WV_OK;
    }

    if (ctx->mode == TVOS_WV_MODE_WIDEVINE_DLOPEN && ctx->create_cdm_fn != NULL) {
        set_err(ctx, "Widevine CDM instance requires active license session");
        return TVOS_WV_ERR_DECRYPT_FAILED;
    }

    set_err(ctx, "unsupported decrypt context mode");
    return TVOS_WV_ERR_DECRYPT_FAILED;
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
    if (ctx->dl_handle) {
        dlclose(ctx->dl_handle);
        ctx->dl_handle = NULL;
    }
    memset(ctx->key, 0, sizeof(ctx->key));
    memset(ctx->iv, 0, sizeof(ctx->iv));
    free(ctx);
}

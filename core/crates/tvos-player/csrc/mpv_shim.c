#include <mpv/client.h>
#include <mpv/render.h>
#include <mpv/render_gl.h>
#include <stddef.h>
#include <stdint.h>

mpv_handle *tvos_mpv_create(void) {
    return mpv_create();
}

int tvos_mpv_init(mpv_handle *ctx) {
    if (!ctx) {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    return mpv_initialize(ctx);
}

int tvos_mpv_command(mpv_handle *ctx, const char **args) {
    if (!ctx || !args) {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    return mpv_command(ctx, args);
}

int tvos_mpv_set_option_string(mpv_handle *ctx, const char *name, const char *value) {
    if (!ctx || !name || !value) {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    return mpv_set_option_string(ctx, name, value);
}

int tvos_mpv_set_property_string(mpv_handle *ctx, const char *name, const char *value) {
    if (!ctx || !name || !value) {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    return mpv_set_property_string(ctx, name, value);
}

char *tvos_mpv_get_property_string(mpv_handle *ctx, const char *name) {
    if (!ctx || !name) {
        return NULL;
    }
    return mpv_get_property_string(ctx, name);
}

void tvos_mpv_free_string(char *str) {
    if (str) {
        mpv_free(str);
    }
}

int tvos_mpv_get_double(mpv_handle *ctx, const char *name, double *out_value) {
    if (!ctx || !name || !out_value) {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    return mpv_get_property(ctx, name, MPV_FORMAT_DOUBLE, out_value);
}

int tvos_mpv_set_double(mpv_handle *ctx, const char *name, double value) {
    if (!ctx || !name) {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    return mpv_set_property(ctx, name, MPV_FORMAT_DOUBLE, &value);
}

int tvos_mpv_get_flag(mpv_handle *ctx, const char *name, int *out_flag) {
    if (!ctx || !name || !out_flag) {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    return mpv_get_property(ctx, name, MPV_FORMAT_FLAG, out_flag);
}

int tvos_mpv_set_flag(mpv_handle *ctx, const char *name, int flag) {
    if (!ctx || !name) {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    int val = flag ? 1 : 0;
    return mpv_set_property(ctx, name, MPV_FORMAT_FLAG, &val);
}

int tvos_mpv_poll_event(mpv_handle *ctx, int *out_end_reason, int *out_end_error) {
    if (!ctx) {
        return MPV_EVENT_NONE;
    }
    mpv_event *ev = mpv_wait_event(ctx, 0.0);
    if (!ev) {
        return MPV_EVENT_NONE;
    }
    if (ev->event_id == MPV_EVENT_END_FILE && ev->data) {
        mpv_event_end_file *ef = (mpv_event_end_file *)ev->data;
        if (out_end_reason) {
            *out_end_reason = (int)ef->reason;
        }
        if (out_end_error) {
            *out_end_error = ef->error;
        }
    }
    return (int)ev->event_id;
}

const char *tvos_mpv_error_string(int error) {
    return mpv_error_string(error);
}

void tvos_mpv_destroy(mpv_handle *ctx) {
    if (ctx) {
        mpv_terminate_destroy(ctx);
    }
}

typedef void *(*tvos_mpv_get_proc_address_fn)(void *ctx, const char *name);

int tvos_mpv_render_context_create(
    mpv_handle *ctx,
    tvos_mpv_get_proc_address_fn get_proc_address,
    void *get_proc_address_ctx,
    mpv_render_context **out_render_ctx
) {
    if (!ctx || !get_proc_address || !out_render_ctx) {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    *out_render_ctx = NULL;

    mpv_opengl_init_params gl_init = {
        .get_proc_address = get_proc_address,
        .get_proc_address_ctx = get_proc_address_ctx,
    };
    mpv_render_param params[] = {
        { MPV_RENDER_PARAM_API_TYPE, MPV_RENDER_API_TYPE_OPENGL },
        { MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, &gl_init },
        { MPV_RENDER_PARAM_INVALID, NULL },
    };
    return mpv_render_context_create(out_render_ctx, ctx, params);
}

int tvos_mpv_render_context_render(
    mpv_render_context *render_ctx,
    int fbo,
    int width,
    int height,
    int flip_y
) {
    if (!render_ctx || width <= 0 || height <= 0) {
        return MPV_ERROR_INVALID_PARAMETER;
    }
    mpv_opengl_fbo gl_fbo = {
        .fbo = fbo,
        .w = width,
        .h = height,
        .internal_format = 0,
    };
    int flip = flip_y ? 1 : 0;
    mpv_render_param params[] = {
        { MPV_RENDER_PARAM_OPENGL_FBO, &gl_fbo },
        { MPV_RENDER_PARAM_FLIP_Y, &flip },
        { MPV_RENDER_PARAM_INVALID, NULL },
    };
    return mpv_render_context_render(render_ctx, params);
}

uint64_t tvos_mpv_render_context_update(mpv_render_context *render_ctx) {
    if (!render_ctx) {
        return 0;
    }
    return mpv_render_context_update(render_ctx);
}

void tvos_mpv_render_context_report_swap(mpv_render_context *render_ctx) {
    if (render_ctx) {
        mpv_render_context_report_swap(render_ctx);
    }
}

void tvos_mpv_render_context_free(mpv_render_context *render_ctx) {
    if (render_ctx) {
        mpv_render_context_free(render_ctx);
    }
}

#include <mpv/client.h>
#include <stddef.h>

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

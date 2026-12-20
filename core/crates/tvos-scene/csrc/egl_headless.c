#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES3/gl3.h>
#include <stdlib.h>
#include <string.h>

#ifndef EGL_PLATFORM_SURFACELESS_MESA
#define EGL_PLATFORM_SURFACELESS_MESA 0x31DD
#endif

typedef struct TvosEglContext {
    EGLDisplay display;
    EGLContext context;
    EGLSurface surface;
    int is_surfaceless;
} TvosEglContext;

static int has_extension(const char *exts, const char *target) {
    if (!exts || !target) {
        return 0;
    }
    size_t tlen = strlen(target);
    const char *p = exts;
    while ((p = strstr(p, target)) != NULL) {
        int left_ok = (p == exts) || (p[-1] == ' ');
        int right_ok = (p[tlen] == '\0') || (p[tlen] == ' ');
        if (left_ok && right_ok) {
            return 1;
        }
        p += tlen;
    }
    return 0;
}

static EGLDisplay open_surfaceless_or_default_display(int *out_surfaceless) {
    EGLDisplay dpy = EGL_NO_DISPLAY;
    const char *client_exts = eglQueryString(EGL_NO_DISPLAY, EGL_EXTENSIONS);

    if (has_extension(client_exts, "EGL_MESA_platform_surfaceless")) {
        PFNEGLGETPLATFORMDISPLAYEXTPROC get_platform_dpy_ext =
            (PFNEGLGETPLATFORMDISPLAYEXTPROC)eglGetProcAddress("eglGetPlatformDisplayEXT");
        if (get_platform_dpy_ext) {
            dpy = get_platform_dpy_ext(EGL_PLATFORM_SURFACELESS_MESA, EGL_DEFAULT_DISPLAY, NULL);
        }
        if (dpy == EGL_NO_DISPLAY) {
            dpy = eglGetPlatformDisplay(EGL_PLATFORM_SURFACELESS_MESA, (void *)EGL_DEFAULT_DISPLAY, NULL);
        }
        if (dpy != EGL_NO_DISPLAY) {
            EGLint major = 0, minor = 0;
            if (eglInitialize(dpy, &major, &minor)) {
                *out_surfaceless = 1;
                return dpy;
            }
            eglTerminate(dpy);
            dpy = EGL_NO_DISPLAY;
        }
    }

    dpy = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    if (dpy != EGL_NO_DISPLAY) {
        EGLint major = 0, minor = 0;
        if (eglInitialize(dpy, &major, &minor)) {
            *out_surfaceless = 0;
            return dpy;
        }
        eglTerminate(dpy);
    }

    return EGL_NO_DISPLAY;
}

static int choose_headless_config(
    EGLDisplay dpy,
    int surfaceless,
    EGLint renderable_bit,
    EGLConfig *out_config
) {
    EGLConfig cfg = NULL;
    EGLint num_configs = 0;
    if (surfaceless) {
        const EGLint full_attribs[] = {
            EGL_RENDERABLE_TYPE, renderable_bit,
            EGL_RED_SIZE, 8,
            EGL_GREEN_SIZE, 8,
            EGL_BLUE_SIZE, 8,
            EGL_ALPHA_SIZE, 8,
            EGL_STENCIL_SIZE, 8,
            EGL_NONE
        };
        if (eglChooseConfig(dpy, full_attribs, &cfg, 1, &num_configs) && num_configs > 0) {
            *out_config = cfg;
            return 1;
        }
        const EGLint minimal_attribs[] = {
            EGL_RENDERABLE_TYPE, renderable_bit,
            EGL_RED_SIZE, 8,
            EGL_GREEN_SIZE, 8,
            EGL_BLUE_SIZE, 8,
            EGL_ALPHA_SIZE, 8,
            EGL_NONE
        };
        num_configs = 0;
        if (eglChooseConfig(dpy, minimal_attribs, &cfg, 1, &num_configs) && num_configs > 0) {
            *out_config = cfg;
            return 1;
        }
        return 0;
    }

    const EGLint pbuffer_attribs[] = {
        EGL_SURFACE_TYPE, EGL_PBUFFER_BIT,
        EGL_RENDERABLE_TYPE, renderable_bit,
        EGL_RED_SIZE, 8,
        EGL_GREEN_SIZE, 8,
        EGL_BLUE_SIZE, 8,
        EGL_ALPHA_SIZE, 8,
        EGL_STENCIL_SIZE, 8,
        EGL_NONE
    };
    if (eglChooseConfig(dpy, pbuffer_attribs, &cfg, 1, &num_configs) && num_configs > 0) {
        *out_config = cfg;
        return 1;
    }
    return 0;
}

int tvos_egl_create_headless(TvosEglContext **out_ctx, int *out_err) {
    if (!out_ctx) {
        if (out_err) *out_err = EGL_BAD_PARAMETER;
        return -1;
    }
    *out_ctx = NULL;

    int is_surfaceless = 0;
    EGLDisplay dpy = open_surfaceless_or_default_display(&is_surfaceless);
    if (dpy == EGL_NO_DISPLAY) {
        if (out_err) *out_err = (int)eglGetError();
        return -2;
    }

    if (!eglBindAPI(EGL_OPENGL_ES_API)) {
        if (out_err) *out_err = (int)eglGetError();
        eglTerminate(dpy);
        return -3;
    }

    const char *dpy_exts = eglQueryString(dpy, EGL_EXTENSIONS);
    int supports_surfaceless_ctx = has_extension(dpy_exts, "EGL_KHR_surfaceless_context");

    EGLConfig config = NULL;
    EGLSurface surface = EGL_NO_SURFACE;
    EGLint gles_version = 3;
    int used_surfaceless = 0;
    int has_config = 0;

    if (supports_surfaceless_ctx) {
        if (choose_headless_config(dpy, 1, EGL_OPENGL_ES3_BIT, &config)) {
            used_surfaceless = 1;
            has_config = 1;
            gles_version = 3;
        } else if (choose_headless_config(dpy, 1, EGL_OPENGL_ES2_BIT, &config)) {
            used_surfaceless = 1;
            has_config = 1;
            gles_version = 2;
        }
    }

    if (!has_config) {
        if (choose_headless_config(dpy, 0, EGL_OPENGL_ES3_BIT, &config)) {
            has_config = 1;
            gles_version = 3;
        } else if (choose_headless_config(dpy, 0, EGL_OPENGL_ES2_BIT, &config)) {
            has_config = 1;
            gles_version = 2;
        } else {
            if (out_err) *out_err = (int)eglGetError();
            eglTerminate(dpy);
            return -4;
        }
        const EGLint pbuffer_surface_attribs[] = {
            EGL_WIDTH, 16,
            EGL_HEIGHT, 16,
            EGL_NONE
        };
        surface = eglCreatePbufferSurface(dpy, config, pbuffer_surface_attribs);
        if (surface == EGL_NO_SURFACE) {
            if (out_err) *out_err = (int)eglGetError();
            eglTerminate(dpy);
            return -5;
        }
    }

    const EGLint ctx_attribs_es3[] = { EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE };
    const EGLint ctx_attribs_es2[] = { EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE };
    EGLContext ctx = eglCreateContext(
        dpy, config, EGL_NO_CONTEXT,
        gles_version == 3 ? ctx_attribs_es3 : ctx_attribs_es2
    );
    if (ctx == EGL_NO_CONTEXT && gles_version == 3) {
        EGLConfig es2_config = NULL;
        if (choose_headless_config(dpy, used_surfaceless, EGL_OPENGL_ES2_BIT, &es2_config)) {
            if (!used_surfaceless) {
                if (surface != EGL_NO_SURFACE) {
                    eglDestroySurface(dpy, surface);
                }
                const EGLint pbuffer_surface_attribs[] = {
                    EGL_WIDTH, 16,
                    EGL_HEIGHT, 16,
                    EGL_NONE
                };
                surface = eglCreatePbufferSurface(dpy, es2_config, pbuffer_surface_attribs);
                if (surface == EGL_NO_SURFACE) {
                    if (out_err) *out_err = (int)eglGetError();
                    eglTerminate(dpy);
                    return -5;
                }
            }
            config = es2_config;
            ctx = eglCreateContext(dpy, config, EGL_NO_CONTEXT, ctx_attribs_es2);
        }
    }
    if (ctx == EGL_NO_CONTEXT) {
        if (out_err) *out_err = (int)eglGetError();
        if (surface != EGL_NO_SURFACE) {
            eglDestroySurface(dpy, surface);
        }
        eglTerminate(dpy);
        return -6;
    }

    if (!eglMakeCurrent(dpy, surface, surface, ctx)) {
        if (out_err) *out_err = (int)eglGetError();
        eglDestroyContext(dpy, ctx);
        if (surface != EGL_NO_SURFACE) {
            eglDestroySurface(dpy, surface);
        }
        eglTerminate(dpy);
        return -7;
    }

    TvosEglContext *handle = (TvosEglContext *)calloc(1, sizeof(TvosEglContext));
    if (!handle) {
        eglMakeCurrent(dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
        eglDestroyContext(dpy, ctx);
        if (surface != EGL_NO_SURFACE) {
            eglDestroySurface(dpy, surface);
        }
        eglTerminate(dpy);
        if (out_err) *out_err = EGL_BAD_ALLOC;
        return -8;
    }

    handle->display = dpy;
    handle->context = ctx;
    handle->surface = surface;
    handle->is_surfaceless = is_surfaceless;
    *out_ctx = handle;
    if (out_err) *out_err = EGL_SUCCESS;
    return 0;
}

int tvos_egl_make_current(TvosEglContext *ctx) {
    if (!ctx) return -1;
    return eglMakeCurrent(ctx->display, ctx->surface, ctx->surface, ctx->context) ? 0 : -2;
}

int tvos_egl_is_surfaceless(const TvosEglContext *ctx) {
    return ctx ? ctx->is_surfaceless : 0;
}

void *tvos_egl_get_proc_address(const char *name) {
    if (!name) return NULL;
    return (void *)eglGetProcAddress(name);
}

void tvos_egl_destroy(TvosEglContext *ctx) {
    if (!ctx) return;
    eglMakeCurrent(ctx->display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    if (ctx->context != EGL_NO_CONTEXT) {
        eglDestroyContext(ctx->display, ctx->context);
    }
    if (ctx->surface != EGL_NO_SURFACE) {
        eglDestroySurface(ctx->display, ctx->surface);
    }
    if (ctx->display != EGL_NO_DISPLAY) {
        eglTerminate(ctx->display);
    }
    free(ctx);
}

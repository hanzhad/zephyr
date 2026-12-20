#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES3/gl3.h>
#include <errno.h>
#include <fcntl.h>
#include <gbm.h>
#include <poll.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <xf86drm.h>
#include <xf86drmMode.h>

#ifndef EGL_PLATFORM_GBM_KHR
#define EGL_PLATFORM_GBM_KHR 0x31D7
#endif

typedef struct TvosDrmFb {
    int drm_fd;
    uint32_t fb_id;
} TvosDrmFb;

typedef struct TvosGbmKmsSurface {
    int drm_fd;
    uint32_t connector_id;
    uint32_t crtc_id;
    drmModeModeInfo mode;
    drmModeCrtc *saved_crtc;
    struct gbm_device *gbm_dev;
    struct gbm_surface *gbm_surf;
    struct gbm_bo *current_bo;
    EGLDisplay display;
    EGLContext context;
    EGLSurface surface;
    int crtc_set;
    int page_flip_pending;
    uint64_t completed_flips;
} TvosGbmKmsSurface;

static void page_flip_handler(
    int fd,
    unsigned int frame,
    unsigned int sec,
    unsigned int usec,
    void *data
) {
    (void)fd;
    (void)frame;
    (void)sec;
    (void)usec;
    TvosGbmKmsSurface *surf = (TvosGbmKmsSurface *)data;
    if (surf) {
        surf->page_flip_pending = 0;
        surf->completed_flips++;
    }
}

static int wait_for_page_flip(TvosGbmKmsSurface *surf, int timeout_ms, int *out_errno) {
    drmEventContext evctx;
    memset(&evctx, 0, sizeof(evctx));
    evctx.version = DRM_EVENT_CONTEXT_VERSION;
    evctx.page_flip_handler = page_flip_handler;

    while (surf->page_flip_pending) {
        struct pollfd pfd;
        pfd.fd = surf->drm_fd;
        pfd.events = POLLIN;
        pfd.revents = 0;

        int pret = poll(&pfd, 1, timeout_ms);
        if (pret < 0) {
            if (errno == EINTR) {
                continue;
            }
            if (out_errno) *out_errno = errno;
            return -1;
        }
        if (pret == 0) {
            if (out_errno) *out_errno = ETIMEDOUT;
            return -2;
        }
        if (pfd.revents & (POLLERR | POLLHUP | POLLNVAL)) {
            if (out_errno) *out_errno = EIO;
            return -3;
        }
        if (pfd.revents & POLLIN) {
            if (drmHandleEvent(surf->drm_fd, &evctx) != 0) {
                if (out_errno) *out_errno = errno;
                return -4;
            }
        }
    }
    return 0;
}

static void destroy_fb_cb(struct gbm_bo *bo, void *data) {
    (void)bo;
    TvosDrmFb *fb = (TvosDrmFb *)data;
    if (!fb) {
        return;
    }
    if (fb->fb_id != 0 && fb->drm_fd >= 0) {
        drmModeRmFB(fb->drm_fd, fb->fb_id);
    }
    free(fb);
}

static TvosDrmFb *fb_from_bo(int drm_fd, struct gbm_bo *bo) {
    TvosDrmFb *existing = (TvosDrmFb *)gbm_bo_get_user_data(bo);
    if (existing) {
        return existing;
    }

    uint32_t width = gbm_bo_get_width(bo);
    uint32_t height = gbm_bo_get_height(bo);
    uint32_t stride = gbm_bo_get_stride(bo);
    uint32_t handle = gbm_bo_get_handle(bo).u32;
    uint32_t fb_id = 0;

    if (drmModeAddFB(drm_fd, width, height, 24, 32, stride, handle, &fb_id) != 0) {
        return NULL;
    }

    TvosDrmFb *fb = (TvosDrmFb *)calloc(1, sizeof(TvosDrmFb));
    if (!fb) {
        drmModeRmFB(drm_fd, fb_id);
        return NULL;
    }
    fb->drm_fd = drm_fd;
    fb->fb_id = fb_id;
    gbm_bo_set_user_data(bo, fb, destroy_fb_cb);
    return fb;
}

static int find_connected_connector(
    int fd,
    uint32_t *out_connector_id,
    uint32_t *out_crtc_id,
    drmModeModeInfo *out_mode
) {
    drmModeRes *res = drmModeGetResources(fd);
    if (!res) {
        return -1;
    }

    int found = 0;
    for (int i = 0; i < res->count_connectors && !found; i++) {
        drmModeConnector *conn = drmModeGetConnector(fd, res->connectors[i]);
        if (!conn) {
            continue;
        }
        if (conn->connection == DRM_MODE_CONNECTED && conn->count_modes > 0) {
            /* Prefer 1920x1080@60, otherwise DRM_MODE_TYPE_PREFERRED, otherwise mode[0]. */
            drmModeModeInfo chosen = conn->modes[0];
            int have_preferred = 0;
            for (int m = 0; m < conn->count_modes; m++) {
                if (conn->modes[m].hdisplay == 1920 && conn->modes[m].vdisplay == 1080) {
                    chosen = conn->modes[m];
                    have_preferred = 1;
                    break;
                }
                if (!have_preferred && (conn->modes[m].type & DRM_MODE_TYPE_PREFERRED)) {
                    chosen = conn->modes[m];
                    have_preferred = 1;
                }
            }

            uint32_t crtc_id = 0;
            if (conn->encoder_id != 0) {
                drmModeEncoder *enc = drmModeGetEncoder(fd, conn->encoder_id);
                if (enc) {
                    crtc_id = enc->crtc_id;
                    drmModeFreeEncoder(enc);
                }
            }
            if (crtc_id == 0 && res->count_crtcs > 0) {
                crtc_id = res->crtcs[0];
            }

            if (crtc_id != 0) {
                *out_connector_id = conn->connector_id;
                *out_crtc_id = crtc_id;
                *out_mode = chosen;
                found = 1;
            }
        }
        drmModeFreeConnector(conn);
    }

    drmModeFreeResources(res);
    return found ? 0 : -2;
}

int tvos_gbm_kms_create(
    const char *drm_device_path,
    TvosGbmKmsSurface **out_surface,
    int *out_errno
) {
    if (!drm_device_path || !out_surface) {
        if (out_errno) *out_errno = EINVAL;
        return -1;
    }
    *out_surface = NULL;

    int fd = open(drm_device_path, O_RDWR | O_CLOEXEC);
    if (fd < 0) {
        if (out_errno) *out_errno = errno;
        return -2;
    }

    uint32_t connector_id = 0;
    uint32_t crtc_id = 0;
    drmModeModeInfo mode;
    memset(&mode, 0, sizeof(mode));

    if (find_connected_connector(fd, &connector_id, &crtc_id, &mode) != 0) {
        if (out_errno) *out_errno = ENODEV;
        close(fd);
        return -3;
    }

    struct gbm_device *gbm_dev = gbm_create_device(fd);
    if (!gbm_dev) {
        if (out_errno) *out_errno = EIO;
        close(fd);
        return -4;
    }

    struct gbm_surface *gbm_surf = gbm_surface_create(
        gbm_dev,
        mode.hdisplay,
        mode.vdisplay,
        GBM_FORMAT_ARGB8888,
        GBM_BO_USE_SCANOUT | GBM_BO_USE_RENDERING
    );
    if (!gbm_surf) {
        if (out_errno) *out_errno = ENOMEM;
        gbm_device_destroy(gbm_dev);
        close(fd);
        return -5;
    }

    EGLDisplay dpy = eglGetPlatformDisplay(EGL_PLATFORM_GBM_KHR, gbm_dev, NULL);
    if (dpy == EGL_NO_DISPLAY) {
        dpy = eglGetDisplay((EGLNativeDisplayType)gbm_dev);
    }
    EGLint major = 0, minor = 0;
    if (dpy == EGL_NO_DISPLAY || !eglInitialize(dpy, &major, &minor)) {
        if (out_errno) *out_errno = (int)eglGetError();
        gbm_surface_destroy(gbm_surf);
        gbm_device_destroy(gbm_dev);
        close(fd);
        return -6;
    }

    if (!eglBindAPI(EGL_OPENGL_ES_API)) {
        if (out_errno) *out_errno = (int)eglGetError();
        eglTerminate(dpy);
        gbm_surface_destroy(gbm_surf);
        gbm_device_destroy(gbm_dev);
        close(fd);
        return -7;
    }

    const EGLint cfg_attribs_es3[] = {
        EGL_SURFACE_TYPE, EGL_WINDOW_BIT,
        EGL_RENDERABLE_TYPE, EGL_OPENGL_ES3_BIT,
        EGL_RED_SIZE, 8,
        EGL_GREEN_SIZE, 8,
        EGL_BLUE_SIZE, 8,
        EGL_ALPHA_SIZE, 8,
        EGL_STENCIL_SIZE, 8,
        EGL_NONE
    };
    const EGLint cfg_attribs_es2[] = {
        EGL_SURFACE_TYPE, EGL_WINDOW_BIT,
        EGL_RENDERABLE_TYPE, EGL_OPENGL_ES2_BIT,
        EGL_RED_SIZE, 8,
        EGL_GREEN_SIZE, 8,
        EGL_BLUE_SIZE, 8,
        EGL_ALPHA_SIZE, 8,
        EGL_STENCIL_SIZE, 8,
        EGL_NONE
    };
    EGLConfig config = NULL;
    EGLint num_configs = 0;
    EGLint gles_version = 3;
    if (!eglChooseConfig(dpy, cfg_attribs_es3, &config, 1, &num_configs) || num_configs == 0) {
        gles_version = 2;
        num_configs = 0;
        if (!eglChooseConfig(dpy, cfg_attribs_es2, &config, 1, &num_configs) || num_configs == 0) {
            if (out_errno) *out_errno = (int)eglGetError();
            eglTerminate(dpy);
            gbm_surface_destroy(gbm_surf);
            gbm_device_destroy(gbm_dev);
            close(fd);
            return -8;
        }
    }

    const EGLint ctx_attribs_es3[] = { EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE };
    const EGLint ctx_attribs_es2[] = { EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE };
    EGLContext ctx = eglCreateContext(
        dpy, config, EGL_NO_CONTEXT,
        gles_version == 3 ? ctx_attribs_es3 : ctx_attribs_es2
    );
    if (ctx == EGL_NO_CONTEXT && gles_version == 3) {
        num_configs = 0;
        if (eglChooseConfig(dpy, cfg_attribs_es2, &config, 1, &num_configs) && num_configs > 0) {
            ctx = eglCreateContext(dpy, config, EGL_NO_CONTEXT, ctx_attribs_es2);
        }
    }
    if (ctx == EGL_NO_CONTEXT) {
        if (out_errno) *out_errno = (int)eglGetError();
        eglTerminate(dpy);
        gbm_surface_destroy(gbm_surf);
        gbm_device_destroy(gbm_dev);
        close(fd);
        return -9;
    }

    EGLSurface egl_surf = eglCreateWindowSurface(dpy, config, (EGLNativeWindowType)gbm_surf, NULL);
    if (egl_surf == EGL_NO_SURFACE) {
        if (out_errno) *out_errno = (int)eglGetError();
        eglDestroyContext(dpy, ctx);
        eglTerminate(dpy);
        gbm_surface_destroy(gbm_surf);
        gbm_device_destroy(gbm_dev);
        close(fd);
        return -10;
    }

    if (!eglMakeCurrent(dpy, egl_surf, egl_surf, ctx)) {
        if (out_errno) *out_errno = (int)eglGetError();
        eglDestroySurface(dpy, egl_surf);
        eglDestroyContext(dpy, ctx);
        eglTerminate(dpy);
        gbm_surface_destroy(gbm_surf);
        gbm_device_destroy(gbm_dev);
        close(fd);
        return -11;
    }

    TvosGbmKmsSurface *handle = (TvosGbmKmsSurface *)calloc(1, sizeof(TvosGbmKmsSurface));
    if (!handle) {
        if (out_errno) *out_errno = ENOMEM;
        eglMakeCurrent(dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
        eglDestroySurface(dpy, egl_surf);
        eglDestroyContext(dpy, ctx);
        eglTerminate(dpy);
        gbm_surface_destroy(gbm_surf);
        gbm_device_destroy(gbm_dev);
        close(fd);
        return -12;
    }

    handle->drm_fd = fd;
    handle->connector_id = connector_id;
    handle->crtc_id = crtc_id;
    handle->mode = mode;
    handle->saved_crtc = drmModeGetCrtc(fd, crtc_id);
    handle->gbm_dev = gbm_dev;
    handle->gbm_surf = gbm_surf;
    handle->current_bo = NULL;
    handle->display = dpy;
    handle->context = ctx;
    handle->surface = egl_surf;
    handle->crtc_set = 0;
    handle->page_flip_pending = 0;
    handle->completed_flips = 0;

    *out_surface = handle;
    if (out_errno) *out_errno = 0;
    return 0;
}

int tvos_gbm_kms_make_current(TvosGbmKmsSurface *surf) {
    if (!surf) return -1;
    return eglMakeCurrent(surf->display, surf->surface, surf->surface, surf->context) ? 0 : -2;
}

int tvos_gbm_kms_present(TvosGbmKmsSurface *surf, int *out_errno) {
    if (!surf) {
        if (out_errno) *out_errno = EINVAL;
        return -1;
    }
    if (!eglSwapBuffers(surf->display, surf->surface)) {
        if (out_errno) *out_errno = (int)eglGetError();
        return -2;
    }

    struct gbm_bo *next_bo = gbm_surface_lock_front_buffer(surf->gbm_surf);
    if (!next_bo) {
        if (out_errno) *out_errno = EIO;
        return -3;
    }

    TvosDrmFb *fb = fb_from_bo(surf->drm_fd, next_bo);
    if (!fb) {
        if (out_errno) *out_errno = errno;
        gbm_surface_release_buffer(surf->gbm_surf, next_bo);
        return -4;
    }

    int rc = 0;
    if (!surf->crtc_set) {
        rc = drmModeSetCrtc(
            surf->drm_fd,
            surf->crtc_id,
            fb->fb_id,
            0,
            0,
            &surf->connector_id,
            1,
            &surf->mode
        );
        if (rc == 0) {
            surf->crtc_set = 1;
        }
    } else {
        surf->page_flip_pending = 1;
        rc = drmModePageFlip(
            surf->drm_fd,
            surf->crtc_id,
            fb->fb_id,
            DRM_MODE_PAGE_FLIP_EVENT,
            surf
        );
        if (rc == 0) {
            int wait_rc = wait_for_page_flip(surf, 1000, out_errno);
            if (wait_rc != 0) {
                surf->page_flip_pending = 0;
                gbm_surface_release_buffer(surf->gbm_surf, next_bo);
                return -6;
            }
        } else {
            surf->page_flip_pending = 0;
            rc = drmModeSetCrtc(
                surf->drm_fd,
                surf->crtc_id,
                fb->fb_id,
                0,
                0,
                &surf->connector_id,
                1,
                &surf->mode
            );
        }
    }

    if (rc != 0) {
        if (out_errno) *out_errno = errno;
        gbm_surface_release_buffer(surf->gbm_surf, next_bo);
        return -5;
    }

    if (surf->current_bo) {
        gbm_surface_release_buffer(surf->gbm_surf, surf->current_bo);
    }
    surf->current_bo = next_bo;
    if (out_errno) *out_errno = 0;
    return 0;
}

uint32_t tvos_gbm_kms_width(const TvosGbmKmsSurface *surf) {
    return surf ? surf->mode.hdisplay : 0;
}

uint32_t tvos_gbm_kms_height(const TvosGbmKmsSurface *surf) {
    return surf ? surf->mode.vdisplay : 0;
}

uint64_t tvos_gbm_kms_completed_flips(const TvosGbmKmsSurface *surf) {
    return surf ? surf->completed_flips : 0;
}

int tvos_gbm_kms_page_flip_pending(const TvosGbmKmsSurface *surf) {
    return surf ? surf->page_flip_pending : 0;
}

int tvos_gbm_kms_drm_fd(const TvosGbmKmsSurface *surf) {
    return surf ? surf->drm_fd : -1;
}

void *tvos_gbm_kms_get_proc_address(const char *name) {
    if (!name) return NULL;
    return (void *)eglGetProcAddress(name);
}

void tvos_gbm_kms_destroy(TvosGbmKmsSurface *surf) {
    if (!surf) return;
    if (surf->saved_crtc && surf->drm_fd >= 0) {
        drmModeSetCrtc(
            surf->drm_fd,
            surf->saved_crtc->crtc_id,
            surf->saved_crtc->buffer_id,
            surf->saved_crtc->x,
            surf->saved_crtc->y,
            &surf->connector_id,
            1,
            &surf->saved_crtc->mode
        );
        drmModeFreeCrtc(surf->saved_crtc);
    }
    if (surf->current_bo && surf->gbm_surf) {
        gbm_surface_release_buffer(surf->gbm_surf, surf->current_bo);
    }
    if (surf->display != EGL_NO_DISPLAY) {
        eglMakeCurrent(surf->display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
        if (surf->context != EGL_NO_CONTEXT) {
            eglDestroyContext(surf->display, surf->context);
        }
        if (surf->surface != EGL_NO_SURFACE) {
            eglDestroySurface(surf->display, surf->surface);
        }
        eglTerminate(surf->display);
    }
    if (surf->gbm_surf) {
        gbm_surface_destroy(surf->gbm_surf);
    }
    if (surf->gbm_dev) {
        gbm_device_destroy(surf->gbm_dev);
    }
    if (surf->drm_fd >= 0) {
        close(surf->drm_fd);
    }
    free(surf);
}

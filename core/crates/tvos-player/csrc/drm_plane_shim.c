#include <errno.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdint.h>
#include <unistd.h>
#include <xf86drm.h>
#include <xf86drmMode.h>

int tvos_drm_open(const char *device_path) {
    if (!device_path || device_path[0] == '\0') {
        return -EINVAL;
    }
    int fd = open(device_path, O_RDWR | O_CLOEXEC);
    if (fd < 0) {
        return -errno;
    }
    return fd;
}

int tvos_drm_probe_planes(
    int fd,
    uint32_t *out_plane_count,
    uint32_t *out_first_plane_id,
    uint32_t *out_first_crtc_id
) {
    if (fd < 0) {
        return -EBADF;
    }

    (void)drmSetClientCap(fd, DRM_CLIENT_CAP_UNIVERSAL_PLANES, 1);

    drmModeResPtr res = drmModeGetResources(fd);
    if (!res) {
        return -ENODEV;
    }

    uint32_t first_crtc = 0u;
    if (res->count_crtcs > 0 && res->crtcs) {
        first_crtc = res->crtcs[0];
    }

    drmModePlaneResPtr planes = drmModeGetPlaneResources(fd);
    if (!planes) {
        drmModeFreeResources(res);
        return -ENODEV;
    }

    uint32_t first_plane = 0u;
    if (planes->count_planes > 0 && planes->planes) {
        for (uint32_t i = 0; i < planes->count_planes; i++) {
            drmModePlanePtr plane = drmModeGetPlane(fd, planes->planes[i]);
            if (plane) {
                if (first_plane == 0u) {
                    first_plane = plane->plane_id;
                }
                drmModeFreePlane(plane);
                if (first_plane != 0u) {
                    break;
                }
            }
        }
    }

    if (out_plane_count) {
        *out_plane_count = planes->count_planes;
    }
    if (out_first_plane_id) {
        *out_first_plane_id = first_plane;
    }
    if (out_first_crtc_id) {
        *out_first_crtc_id = first_crtc;
    }

    drmModeFreePlaneResources(planes);
    drmModeFreeResources(res);
    return 0;
}

int tvos_drm_set_plane(
    int fd,
    uint32_t plane_id,
    uint32_t crtc_id,
    uint32_t fb_id,
    int32_t crtc_x,
    int32_t crtc_y,
    uint32_t crtc_w,
    uint32_t crtc_h,
    uint32_t src_w,
    uint32_t src_h
) {
    if (fd < 0) {
        return -EBADF;
    }
    return drmModeSetPlane(
        fd,
        plane_id,
        crtc_id,
        fb_id,
        0u,
        crtc_x,
        crtc_y,
        crtc_w,
        crtc_h,
        0u,
        0u,
        src_w << 16,
        src_h << 16
    );
}

int tvos_drm_disable_plane(int fd, uint32_t plane_id, uint32_t crtc_id) {
    if (fd < 0) {
        return -EBADF;
    }
    return drmModeSetPlane(fd, plane_id, crtc_id, 0u, 0u, 0, 0, 0u, 0u, 0u, 0u, 0u, 0u);
}

void tvos_drm_close(int fd) {
    if (fd >= 0) {
        close(fd);
    }
}

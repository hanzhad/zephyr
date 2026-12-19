#define _GNU_SOURCE
#include "pipewire_shim.h"

#include <pipewire/pipewire.h>
#include <pthread.h>
#include <stddef.h>

static pthread_mutex_t g_pw_lock = PTHREAD_MUTEX_INITIALIZER;
static int g_pw_initialized = 0;

int tvos_pw_init(void) {
    pthread_mutex_lock(&g_pw_lock);
    if (!g_pw_initialized) {
        pw_init(NULL, NULL);
        g_pw_initialized = 1;
    }
    pthread_mutex_unlock(&g_pw_lock);
    return 0;
}

void tvos_pw_deinit(void) {
    pthread_mutex_lock(&g_pw_lock);
    if (g_pw_initialized) {
        pw_deinit();
        g_pw_initialized = 0;
    }
    pthread_mutex_unlock(&g_pw_lock);
}

const char *tvos_pw_library_version(void) {
    return pw_get_library_version();
}

const char *tvos_pw_headers_version(void) {
    return pw_get_headers_version();
}

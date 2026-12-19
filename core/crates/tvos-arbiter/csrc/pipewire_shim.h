#ifndef TVOS_PIPEWIRE_SHIM_H
#define TVOS_PIPEWIRE_SHIM_H

#ifdef __cplusplus
extern "C" {
#endif

int tvos_pw_init(void);
void tvos_pw_deinit(void);
const char *tvos_pw_library_version(void);
const char *tvos_pw_headers_version(void);

#ifdef __cplusplus
}
#endif

#endif

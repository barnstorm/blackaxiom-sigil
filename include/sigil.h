#ifndef BLACKAXIOM_SIGIL_H
#define BLACKAXIOM_SIGIL_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
/* C calling convention. Supply valid pointer-length views of UTF-8 JSON.
   Read-only public projections may be queried concurrently. Close once after
   all calls finish. Free each successful result once with sigil_free.
   Zero means success. Errors leave output empty. No null inputs except close. */
typedef struct sigil_catalog sigil_catalog;
typedef struct { uint8_t *data; size_t len; } sigil_buffer;
uint32_t sigil_abi_version(void);
int32_t sigil_open(const uint8_t*, size_t, sigil_catalog**);
int32_t sigil_query(const sigil_catalog*, const uint8_t*, size_t, sigil_buffer*);
void sigil_free(sigil_buffer);
void sigil_close(sigil_catalog*);
#ifdef __cplusplus
}
#endif
#endif

#ifndef X_MEMBRANE_H
#define X_MEMBRANE_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct xm_segment xm_segment;

/* UTF-8 names. Creation is exclusive. Open with writable=0 for a reader.
   Failure returns NULL. Close once, after all users have finished. */
xm_segment *xm_create(const char *name, size_t size);
xm_segment *xm_open(const char *name, int writable);
void xm_close(xm_segment *segment);
size_t xm_size(const xm_segment *segment);

/* Returns 0 or -1. Caller supplies a valid buffer of n bytes.
   Use one aligned transfer per scalar, in native byte order. */
int xm_read(const xm_segment *segment, size_t offset, void *dst, size_t n);
int xm_write(const xm_segment *segment, size_t offset, const void *src, size_t n);
/* UTF-8. Valid until the next failure on this thread. */
const char *xm_error(void);

#ifdef __cplusplus
}
#endif
#endif

#ifndef X_MEMBRANE_H
#define X_MEMBRANE_H

#include <stddef.h>
#include <stdint.h>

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

/* Waits until the n bytes at offset differ from old. Returns 1 if they differ
   (at once if they already do), 0 on timeout, -1 on failure or xm_cancel.
   A negative timeout means no limit. Several writes may wake it only once,
   so wait on a counter that every message increments.
   Other threads may use the segment meanwhile. */
int xm_wait(const xm_segment *segment, size_t offset, const void *old, size_t n,
            int64_t timeout_ms);
/* xm_write notifies by itself. Call this after writing to the mapping directly. */
int xm_notify(const xm_segment *segment);
/* Ends current and later xm_wait calls on this handle. Before xm_close, call it
   and let the waiting threads return. */
void xm_cancel(const xm_segment *segment);
/* UTF-8. Valid until the next failure on this thread. */
const char *xm_error(void);

#ifdef __cplusplus
}
#endif
#endif

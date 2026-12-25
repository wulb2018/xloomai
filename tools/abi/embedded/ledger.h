#ifndef X_ABI180_LEDGER_H
#define X_ABI180_LEDGER_H
#include <stdint.h>

/* Single-threaded probe. Handles belong to the creating thread. No object
   addresses cross the boundary. Non-null outputs must be writable and aligned.
   On failure no output is written. */
typedef uint64_t ledger_handle;
typedef int32_t ledger_status;
#define LEDGER_OK INT32_C(0)
#define LEDGER_NULL INT32_C(1)
#define LEDGER_HANDLE INT32_C(2)
#define LEDGER_TOOL INT32_C(3)
#define LEDGER_SIGNATURE INT32_C(4)
#define LEDGER_RUNTIME INT32_C(5)
#define LEDGER_CLEANUP INT32_C(6)
#define LEDGER_SOURCE INT32_C(7)

#define LEDGER_VALID UINT32_C(0)
#define LEDGER_WRONG_SIGNATURE UINT32_C(1)
#define LEDGER_CHANGE UINT32_C(1)
#define LEDGER_CURRENT UINT32_C(2)

typedef struct {
    uint64_t live;
    uint64_t woven;
    uint64_t rejected;
    uint64_t calls;
    uint64_t cleaned;
} ledger_counts;

/* Source selects only two locally built fixtures. No user paths or names. */
ledger_status ledger_create(uint32_t source, ledger_handle *out);
/* CURRENT ignores delta. Only signed inputs within the X operation's range. */
ledger_status ledger_call(ledger_handle handle, uint32_t tool, int64_t delta, int64_t *out);
ledger_status ledger_release(ledger_handle handle);
ledger_status ledger_snapshot(ledger_counts *out);

#endif

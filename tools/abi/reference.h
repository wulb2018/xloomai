#ifndef X_TOOLS_ABI_REFERENCE_H
#define X_TOOLS_ABI_REFERENCE_H

#include <stddef.h>
#include <stdint.h>

typedef struct {
    uint8_t tag;
    long delta;
    uint16_t code;
} abi_inner;

typedef struct {
    int32_t id;
    abi_inner inner;
    double scale;
    uint8_t flags;
} abi_record;

typedef uint32_t (*abi_callback)(void *context, uint8_t byte);

/* Record input is copied. Toggles tag, code and flags, and negates scale. */
abi_record abi_transform(abi_record input);

/* Input may be NULL only at length zero. The callback runs inline in byte
   order. On success write the sum of its results modulo 2^32. Invalid
   arguments return -1 before any call or output write. */
int abi_visit(const uint8_t *input, size_t length, abi_callback callback,
              void *context, uint32_t *out);

#endif

#include "sample.h"

static uint32_t identity(void *context, uint8_t byte) {
    (void)context;
    return byte;
}

/* Keep the synchronous callback and context entirely on the C side. */
int abi_sum(const uint8_t *input, size_t length, uint32_t *out) {
    if (length && input[0] == 255) return -2;
    return abi_visit(input, length, identity, NULL, out);
}

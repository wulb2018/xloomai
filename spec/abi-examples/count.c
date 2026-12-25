/* The two generated headers declare the C callback API and its value-only wrapper. */
#include "visit.h"
#include "count.h"

static uint32_t match_byte(void *context, uint8_t value) {
    const uint8_t *needle = context;
    return value == *needle ? 1u : 0u;
}

/* abi_visit invokes inline and stores neither address. No static state. */
int abi_count(const uint8_t *input, size_t length, uint8_t needle, uint32_t *out) {
    if (length > UINT32_MAX) {
        return -2;
    }
    return abi_visit(input, length, match_byte, &needle, out);
}

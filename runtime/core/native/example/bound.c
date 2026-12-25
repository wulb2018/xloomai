#include "bound.h"

int abi_sum(const uint8_t *input, size_t length, uint32_t *out) {
    if (!out || (!input && length)) return -1;
    if (length && input[0] == 255) return -2;
    uint32_t total = 0;
    for (size_t i = 0; i < length; ++i) total += input[i];
    *out = total;
    return 0;
}

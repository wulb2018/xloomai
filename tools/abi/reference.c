#include "reference.h"

abi_record abi_transform(abi_record input) {
    input.flags ^= 0xa5u;
    input.inner.code ^= 0x5a5au;
    input.inner.tag ^= 0xffu;
    input.scale = -input.scale;
    return input;
}

int abi_visit(const uint8_t *input, size_t length, abi_callback callback,
              void *context, uint32_t *out) {
    if ((!input && length) || !callback || !out) {
        return -1;
    }
    uint32_t sum = 0;
    for (size_t i = 0; i < length; ++i) {
        sum += callback(context, input[i]);
    }
    *out = sum;
    return 0;
}

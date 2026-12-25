#include "reference.h"

#include <inttypes.h>
#include <limits.h>
#include <stdio.h>

#if defined(_MSC_VER) && defined(_M_X64)
#define TARGET "x86_64-pc-windows-msvc"
#elif defined(__linux__) && defined(__x86_64__) && !defined(__ILP32__)
#define TARGET "x86_64-linux"
#else
#error This reference currently covers only MSVC x64 and Linux x86_64 LP64
#endif

typedef struct {
    uint32_t calls;
    uint32_t state;
} context_t;

static uint32_t collect(void *context, uint8_t byte) {
    context_t *c = context;
    ++c->calls;
    c->state = c->state * 31u + byte;
    return c->state;
}

#define FIELD(type, field) offsetof(type, field)
#define WIDTH(type) printf("\"" #type "\":%zu", sizeof(type) * CHAR_BIT)

int main(void) {
    const abi_record arg = {-17, {3, -1234567L, 0x1234}, 1.25, 0x81};
    abi_record ret = abi_transform(arg);
    const uint8_t bytes[] = {0x41, 0, 0xff, 0x80, 0x42};
    context_t ctx = {0, 7};
    uint32_t sum = 0, empty = 99, sentinel = 99;
    int status = abi_visit(bytes, sizeof bytes, collect, &ctx, &sum);
    int zero = abi_visit(NULL, 0, collect, &ctx, &empty);
    int bad = abi_visit(NULL, 1, collect, &ctx, &sentinel);

    printf("{\n  \"target\":\"" TARGET "\",\n  \"width_bits\":{");
    WIDTH(char); printf(","); WIDTH(short); printf(","); WIDTH(int);
    printf(","); WIDTH(long); printf(","); WIDTH(long long);
    printf(","); WIDTH(float); printf(","); WIDTH(double);
    printf(","); WIDTH(long double); printf(","); WIDTH(size_t);
    printf(","); WIDTH(wchar_t); printf(","); WIDTH(void *);
    printf(","); WIDTH(abi_callback);
    printf("},\n  \"layout_bytes\":{\n");
    printf("    \"abi_inner\":{\"size\":%zu,\"align\":%zu,"
           "\"tag\":%zu,\"delta\":%zu,\"code\":%zu},\n",
           sizeof(abi_inner), _Alignof(abi_inner), FIELD(abi_inner, tag),
           FIELD(abi_inner, delta), FIELD(abi_inner, code));
    printf("    \"abi_record\":{\"size\":%zu,\"align\":%zu,"
           "\"id\":%zu,\"inner\":%zu,\"scale\":%zu,\"flags\":%zu}},\n",
           sizeof(abi_record), _Alignof(abi_record), FIELD(abi_record, id),
           FIELD(abi_record, inner), FIELD(abi_record, scale), FIELD(abi_record, flags));
    printf("  \"results\":{\n");
    printf("    \"returned\":{\"id\":%" PRId32 ",\"tag\":%u,\"delta\":%ld,"
           "\"code\":%u,\"scale\":%.2f,\"flags\":%u},\n",
           ret.id, (unsigned)ret.inner.tag, ret.inner.delta,
           (unsigned)ret.inner.code, ret.scale, (unsigned)ret.flags);
    printf("    \"visit\":{\"status\":%d,\"sum\":%" PRIu32 ",\"calls\":%" PRIu32
           ",\"state\":%" PRIu32 "},\n", status, sum, ctx.calls, ctx.state);
    printf("    \"empty\":{\"status\":%d,\"out\":%" PRIu32 "},\n", zero, empty);
    printf("    \"invalid\":{\"status\":%d,\"out\":%" PRIu32 "}\n  }\n}\n", bad, sentinel);
    return !(ret.id == -17 && ret.inner.tag == 252 && ret.inner.delta == -1234567L &&
             ret.inner.code == 0x486e && ret.scale == -1.25 && ret.flags == 0x24 &&
             status == 0 && ctx.calls == 5 && sum == 269371387u && ctx.state == 260682011u &&
             zero == 0 && empty == 0 && bad == -1 && sentinel == 99);
}

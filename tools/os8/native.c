/* Observe exports only while the build's own module is loaded. */
#include <stdint.h>
#include <stdio.h>
#include "native.h"
#ifdef _WIN32
#include <windows.h>
#else
#include <dlfcn.h>
#endif

typedef int32_t (*Measure)(int64_t, int64_t *);
typedef int32_t (*Entry)(int64_t *);
struct Packet { uint8_t kind; long size; int64_t total; };

int main(void) {
    const int64_t seeds[] = {0, -1, 7, INT64_MAX, INT64_MIN, INT64_MIN + 1};
    for (int round = 0; round < 4; ++round) {
#ifdef _WIN32
        HMODULE module = LoadLibraryW(L".\\xnative.dll");
        if (!module) return 1;
        Entry entry = (Entry)GetProcAddress(module, "xn_entry");
        Measure measure = (Measure)GetProcAddress(module, "xn_measure");
#else
        void *module = dlopen("./libxnative.so", RTLD_NOW | RTLD_LOCAL);
        if (!module) return 1;
        Entry entry = (Entry)dlsym(module, "xn_entry");
        Measure measure = (Measure)dlsym(module, "xn_measure");
#endif
        int64_t result = 0;
        if (!entry || !measure || entry(&result) || result != sizeof(struct Packet)) return 2;
        if (measure(0, NULL) != 1) return 3;
        for (unsigned i = 0; i < sizeof seeds / sizeof *seeds; ++i) {
            if (measure(seeds[i], &result) ||
                (uint64_t)result != (uint64_t)seeds[i] * 2 + 1) return 4;
        }
#ifdef _WIN32
        if (!FreeLibrary(module)) return 5;
#else
        if (dlclose(module)) return 5;
#endif
    }
    printf("packet=%u calls=24 releases=4\n", (unsigned)sizeof(struct Packet));
    return 0;
}

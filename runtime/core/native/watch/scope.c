/* One borrowed pair for the duration of a synchronous adapter call. */
#include <stdint.h>
#include "scope.h"
#ifdef _WIN32
#define LOCAL __declspec(thread)
#else
#define LOCAL _Thread_local
#endif

static LOCAL int active;
static LOCAL x_watch_scope current;

int x_directory_scope_v1(intptr_t directory, intptr_t cancel) {
    if (directory == -1 && cancel == -1) {
        active = 0;
        current = (x_watch_scope){0};
        return 1;
    }
    if (active || directory == -1 || cancel == -1) return 0;
#ifdef _WIN32
    current.directory = (HANDLE)directory;
    current.cancel = (HANDLE)cancel;
#else
    current.directory = (int)directory;
    current.cancel = (int)cancel;
#endif
    active = 1;
    return 1;
}

int x_watch_current(x_watch_scope *scope) {
    if (!active || !scope) return 0;
    *scope = current;
    return 1;
}

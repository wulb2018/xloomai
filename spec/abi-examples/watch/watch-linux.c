#define _GNU_SOURCE
#include "watch.h"
#include "scope.h"
#include <errno.h>
#include <poll.h>
#include <stdio.h>
#include <sys/inotify.h>
#include <unistd.h>

int x_watch(uint32_t timeout_ms, x_watch_batch *out) {
    if (!out || timeout_ms > 30000) return -1;
    x_watch_scope scope;
    if (!x_watch_current(&scope) || scope.directory < 0 || scope.cancel < 0) return -2;
    x_watch_batch batch = {0};
    batch.platform = 2;
    int notify = inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
    if (notify < 0) goto failed;
    char path[64];
    int n = snprintf(path, sizeof path, "/proc/self/fd/%d", scope.directory);
    if (n < 0 || (size_t)n >= sizeof path) {
        errno = EINVAL;
        goto failed;
    }
    uint32_t mask = IN_ONLYDIR | IN_CREATE | IN_DELETE | IN_MOVED_FROM |
        IN_MOVED_TO | IN_MODIFY | IN_ATTRIB | IN_DELETE_SELF | IN_MOVE_SELF;
    if (inotify_add_watch(notify, path, mask) < 0) goto failed;
    struct pollfd events[2] = {{scope.cancel, POLLIN, 0}, {notify, POLLIN, 0}};
    int ready = poll(events, 2, (int)timeout_ms);
    if (ready < 0) goto failed;
    if (events[0].revents) {
        batch.status = 3;
    } else if (!ready) {
        batch.status = 1;
    } else if (events[1].revents != POLLIN) {
        batch.status = 2;
    } else {
        ssize_t got = read(notify, batch.data, sizeof batch.data);
        if (got < 0) goto failed;
        batch.used = (uint32_t)got;
        if (!got) batch.status = 2;
    }
    goto finish;
failed:
    batch.os_code = (uint32_t)errno;
    batch.status = 4;
finish:
    if (notify >= 0) close(notify);
    *out = batch;
    return 0;
}

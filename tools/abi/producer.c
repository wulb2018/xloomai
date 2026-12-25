/* 174. One owner posts at most one command at a time. The two signals
   publish the command and then the result. Zero is the final command. */
#include <stdint.h>
#include <stdlib.h>

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <process.h>
typedef HANDLE signal_t;
static int init_signal(signal_t *s) {
    *s = CreateEventW(NULL, FALSE, FALSE, NULL);
    return *s != NULL;
}
static int wake(signal_t *s) { return SetEvent(*s) != 0; }
static int wait_signal(signal_t *s) { return WaitForSingleObject(*s, INFINITE) == WAIT_OBJECT_0; }
static int destroy_signal(signal_t *s) { return CloseHandle(*s) != 0; }
#else
#include <errno.h>
#include <pthread.h>
#include <semaphore.h>
typedef sem_t signal_t;
static int init_signal(signal_t *s) { return sem_init(s, 0, 0) == 0; }
static int wake(signal_t *s) { return sem_post(s) == 0; }
static int wait_signal(signal_t *s) {
    int rc;
    do { rc = sem_wait(s); } while (rc && errno == EINTR);
    return rc == 0;
}
static int destroy_signal(signal_t *s) { return sem_destroy(s) == 0; }
#endif

typedef int (*notify_fn)(void *, const uint8_t *, size_t);
typedef struct {
    notify_fn notify;
    void *context;
    signal_t command, returned;
    uint8_t marker;
    int result;
#ifdef _WIN32
    HANDLE thread;
#else
    pthread_t thread;
#endif
} worker;

#ifdef _WIN32
static unsigned __stdcall produce(void *arg)
#else
static void *produce(void *arg)
#endif
{
    worker *w = arg;
    for (;;) {
        if (!wait_signal(&w->command)) abort();
        if (!w->marker) break;
        /* Stack storage is valid only for the call. */
        const uint8_t packet[] = {w->marker, 0, 255, 128};
        w->result = w->notify(w->context, packet, sizeof packet);
        if (!wake(&w->returned)) abort();
    }
    return 0;
}

worker *abi_start(notify_fn notify, void *context) {
    if (!notify || !context) return NULL;
    worker *w = calloc(1, sizeof *w);
    if (!w) return NULL;
    w->notify = notify;
    w->context = context;
    if (!init_signal(&w->command)) goto fail;
    if (!init_signal(&w->returned)) goto command;
#ifdef _WIN32
    w->thread = (HANDLE)_beginthreadex(NULL, 0, produce, w, 0, NULL);
    if (w->thread) return w;
#else
    if (pthread_create(&w->thread, NULL, produce, w) == 0) return w;
#endif
    destroy_signal(&w->returned);
command:
    destroy_signal(&w->command);
fail:
    free(w);
    return NULL;
}

int abi_post(worker *w, uint8_t marker) {
    w->marker = marker;
    return wake(&w->command);
}

/* A reply proves the foreign call has actually returned to C. */
int abi_take(worker *w) {
    return wait_signal(&w->returned) ? w->result : -1;
}

/* Only the registering thread joins, after posting zero. */
int abi_join(worker *w) {
#ifdef _WIN32
    if (WaitForSingleObject(w->thread, INFINITE) != WAIT_OBJECT_0) return 0;
    if (!CloseHandle(w->thread)) return 0;
#else
    if (pthread_join(w->thread, NULL) != 0) return 0;
#endif
    int ok = destroy_signal(&w->returned);
    if (!destroy_signal(&w->command)) ok = 0;
    free(w);
    return ok;
}

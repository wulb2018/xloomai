/* Framework serializes every transition. No platform objects enter X. */
#ifndef X_EVENT_H
#define X_EVENT_H

enum x_stage { X_EMPTY, X_PREPARED, X_READY, X_STOPPING, X_RELEASED };
enum x_action { X_PREPARE, X_PUBLISH, X_BEGIN, X_FINISH, X_STOP, X_QUIESCED, X_RELEASE };
enum x_status { X_OK, X_PHASE, X_STALE, X_BUSY, X_RANGE, X_PENDING };

/* Zero once before first use. One caller-owned instance per source.
 * A released instance retains its last generation until it is discarded. */
struct x_event {
    long long generation;
    long long total;
    long long sequence;
    long long pending_delta;
    unsigned int stage;
    unsigned int quiesced;
};

int x_transition(struct x_event *event, unsigned int action,
                 long long generation, long long delta);
#endif

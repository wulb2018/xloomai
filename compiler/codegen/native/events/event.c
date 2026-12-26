/* Portable lifecycle logic only. Caller must hold the instance lock and
 * retain the context through any outstanding callback. No blocking here. */
#include "event.h"
#include "count.h"

#define X_MAX 9223372036854775807LL

int x_transition(struct x_event *e, unsigned int action,
                 long long generation, long long delta) {
    if (action == X_PREPARE) {
        if (e->stage != X_EMPTY && e->stage != X_RELEASED)
            return X_PHASE;
        if (generation <= e->generation)
            return X_STALE;
        e->generation = generation;
        e->total = e->sequence = e->pending_delta = 0;
        e->quiesced = 0;
        e->stage = X_PREPARED;
        return X_OK;
    }
    if (generation != e->generation)
        return X_STALE;
    switch (action) {
    case X_PUBLISH:
        if (e->stage != X_PREPARED)
            return X_PHASE;
        e->stage = X_READY;
        return X_OK;
    case X_BEGIN:
        if (e->stage != X_READY)
            return X_PHASE;
        if (e->pending_delta)
            return X_BUSY;
        if (delta < 1 || delta > 65535 || e->sequence == X_MAX ||
            e->total > X_MAX - delta)
            return X_RANGE;
        e->pending_delta = delta;
        ++e->sequence;
        return X_OK;
    case X_FINISH:
        /* The owning callback echoes the sequence it reserved at BEGIN.
         * Repeated or late completions cannot consume another callback. */
        if (!e->pending_delta || delta != e->sequence)
            return X_STALE;
        e->total = x_accumulate(e->total, e->pending_delta);
        e->pending_delta = 0;
        return X_OK;
    case X_STOP:
        if (e->stage == X_EMPTY || e->stage == X_RELEASED)
            return X_PHASE;
        e->stage = X_STOPPING;
        return X_OK;
    case X_QUIESCED:
        if (e->stage != X_STOPPING)
            return X_PHASE;
        /* Only the source owner can attest cancellation, outside its callback. */
        e->quiesced = 1;
        return X_OK;
    case X_RELEASE:
        if (e->stage != X_STOPPING)
            return X_PHASE;
        if (!e->quiesced || e->pending_delta)
            return X_PENDING;
        e->stage = X_RELEASED;
        return X_OK;
    default:
        return X_PHASE;
    }
}

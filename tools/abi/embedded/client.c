/* The client drives the two tools. Only the X strand computes and stores the total. */
#include "ledger.h"
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>

#define CHECK(expr) do { if (!(expr)) { \
    fprintf(stderr, "client check failed at line %d\n", __LINE__); exit(1); \
} } while (0)

static void status(const char *name, ledger_status got, ledger_status expected) {
    if (got != expected) {
        fprintf(stderr, "%s: status %" PRId32 " expected %" PRId32 "\n", name, got, expected);
        exit(1);
    }
    printf("status %s %" PRId32 "\n", name, got);
}

static ledger_handle create(void) {
    ledger_handle h = 0;
    ledger_status code = ledger_create(LEDGER_VALID, &h);
    if (code != LEDGER_OK) fprintf(stderr, "create: %" PRId32 "\n", code);
    CHECK(code == LEDGER_OK && h != 0);
    return h;
}

static int64_t observe(const char *slot, ledger_handle h, uint32_t op, int64_t arg) {
    int64_t result = INT64_MIN;
    CHECK(ledger_call(h, op, arg, &result) == LEDGER_OK);
    printf("value %s %s %" PRId64 " %" PRId64 "\n", slot,
           op == LEDGER_CURRENT ? "current" : "change", arg, result);
    return result;
}

static void denied(const char *name, ledger_handle h, uint32_t op, ledger_status expected) {
    int64_t out = INT64_MIN;
    status(name, ledger_call(h, op, 17, &out), expected);
    CHECK(out == INT64_MIN);
}

static ledger_counts counts(const char *name) {
    ledger_counts s;
    CHECK(ledger_snapshot(&s) == LEDGER_OK);
    printf("counts %s %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 "\n",
           name, s.live, s.woven, s.rejected, s.calls, s.cleaned);
    return s;
}

int main(void) {
    ledger_handle sentinel = UINT64_MAX;
    status("null_create", ledger_create(LEDGER_VALID, NULL), LEDGER_NULL);
    status("null_snapshot", ledger_snapshot(NULL), LEDGER_NULL);
    status("unknown_source", ledger_create(99, &sentinel), LEDGER_SOURCE);
    CHECK(sentinel == UINT64_MAX);
    denied("unknown_handle", UINT64_MAX, LEDGER_CHANGE, LEDGER_HANDLE);
    status("wrong_signature", ledger_create(LEDGER_WRONG_SIGNATURE, &sentinel), LEDGER_SIGNATURE);
    CHECK(sentinel == UINT64_MAX);
    ledger_counts bad = counts("after_rejection");
    CHECK(bad.live == 0 && bad.woven == 1 && bad.rejected == 1 && bad.cleaned == 1 && bad.calls == 0);

    ledger_handle a = create();
    ledger_handle b = create();
    CHECK(a != b && counts("both").live == 2);
    int64_t initial = observe("A", a, LEDGER_CURRENT, 0);
    int64_t first = observe("A", a, LEDGER_CHANGE, INT64_C(4294967301));
    CHECK(first != initial && observe("B", b, LEDGER_CURRENT, 0) == initial);
    int64_t second = observe("B", b, LEDGER_CHANGE, -INT64_C(23));
    CHECK(second != initial && second != first);
    CHECK(observe("A", a, LEDGER_CURRENT, 0) == first);
    CHECK(observe("A", a, LEDGER_CURRENT, 0) == first);
    denied("unknown_tool", a, 99, LEDGER_TOOL);
    status("null_change", ledger_call(a, LEDGER_CHANGE, 5, NULL), LEDGER_NULL);
    CHECK(observe("A", a, LEDGER_CURRENT, 0) == first);
    CHECK(observe("A", a, LEDGER_CHANGE, -INT64_C(4294967302)) != first);
    CHECK(observe("B", b, LEDGER_CURRENT, 0) == second);

    status("release_a", ledger_release(a), LEDGER_OK);
    status("double_release", ledger_release(a), LEDGER_HANDLE);
    denied("retired", a, LEDGER_CURRENT, LEDGER_HANDLE);
    ledger_handle c = create();
    CHECK(c != a && c != b);
    denied("old_after_create", a, LEDGER_CHANGE, LEDGER_HANDLE);
    status("stale_release", ledger_release(a), LEDGER_HANDLE);
    CHECK(observe("C", c, LEDGER_CURRENT, 0) == initial);
    CHECK(observe("C", c, LEDGER_CHANGE, INT64_C(7)) != initial);
    CHECK(observe("B", b, LEDGER_CURRENT, 0) == second);
    status("release_b", ledger_release(b), LEDGER_OK);
    status("release_c", ledger_release(c), LEDGER_OK);
    ledger_counts end = counts("end");
    CHECK(end.live == 0 && end.woven == 4 && end.cleaned == end.woven && end.rejected == 1);
    return 0;
}

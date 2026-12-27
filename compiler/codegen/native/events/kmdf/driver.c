/* R38: root-enumerated synthetic device, no user I/O or external sources. */
#include <ntddk.h>
#pragma warning(push)
#pragma warning(disable:4324) /* WDF_REQUEST_PARAMETERS alignment */
#include <wdf.h>
#pragma warning(pop)
#include "../event.h"

C_ASSERT(sizeof(struct x_event) == 40);
C_ASSERT(__alignof(struct x_event) == 8);
C_ASSERT(FIELD_OFFSET(struct x_event, pending_delta) == 24);

typedef struct _COUNTER {
    struct x_event state;
    WDFWAITLOCK lock;
    WDFWORKITEM work;
    LONG64 ticket;
    ULONG accepted, rejected;
} COUNTER;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(COUNTER, CounterOf)
static volatile LONG64 nextGeneration;

DRIVER_INITIALIZE DriverEntry;
EVT_WDF_DRIVER_DEVICE_ADD AddDevice;
EVT_WDF_DRIVER_UNLOAD Unload;
EVT_WDF_DEVICE_D0_ENTRY Start;
EVT_WDF_DEVICE_D0_EXIT Stop;
EVT_WDF_WORKITEM Count;
EVT_WDF_OBJECT_CONTEXT_DESTROY DestroyDevice;
EVT_WDF_OBJECT_CONTEXT_DESTROY DestroyWork;
EVT_WDF_OBJECT_CONTEXT_DESTROY DestroyLock;

#define TRACE(...) ((void)DbgPrintEx(DPFLTR_IHVDRIVER_ID, DPFLTR_INFO_LEVEL, "XR38 " __VA_ARGS__))

_Use_decl_annotations_
NTSTATUS DriverEntry(PDRIVER_OBJECT driver, PUNICODE_STRING path)
{
    WDF_DRIVER_CONFIG config;
    WDF_DRIVER_CONFIG_INIT(&config, AddDevice);
    config.EvtDriverUnload = Unload;
    return WdfDriverCreate(driver, path, WDF_NO_OBJECT_ATTRIBUTES, &config, WDF_NO_HANDLE);
}

_Use_decl_annotations_
NTSTATUS AddDevice(WDFDRIVER driver, PWDFDEVICE_INIT init)
{
    WDF_PNPPOWER_EVENT_CALLBACKS power;
    WDF_OBJECT_ATTRIBUTES attr;
    WDF_WORKITEM_CONFIG item;
    WDFDEVICE device;
    COUNTER *c;
    NTSTATUS status;
    UNREFERENCED_PARAMETER(driver);

    WDF_PNPPOWER_EVENT_CALLBACKS_INIT(&power);
    power.EvtDeviceD0Entry = Start;
    power.EvtDeviceD0Exit = Stop;
    WdfDeviceInitSetPnpPowerEventCallbacks(init, &power);
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attr, COUNTER);
    attr.ExecutionLevel = WdfExecutionLevelPassive;
    attr.SynchronizationScope = WdfSynchronizationScopeNone;
    attr.EvtDestroyCallback = DestroyDevice;
    status = WdfDeviceCreate(&init, &attr, &device);
    if (!NT_SUCCESS(status)) {
        TRACE("device failed=%08lx\n", (ULONG)status);
        return status;
    }

    /* Zeroed device context. Framework deletes both children on add failure. */
    c = CounterOf(device);
    WDF_OBJECT_ATTRIBUTES_INIT(&attr);
    attr.ParentObject = device;
    attr.EvtDestroyCallback = DestroyLock;
    status = WdfWaitLockCreate(&attr, &c->lock);
    if (!NT_SUCCESS(status)) {
        TRACE("lock failed=%08lx\n", (ULONG)status);
        return status;
    }
    WDF_WORKITEM_CONFIG_INIT(&item, Count);
    item.AutomaticSerialization = FALSE;
    attr.EvtDestroyCallback = DestroyWork;
    status = WdfWorkItemCreate(&item, &attr, &c->work);
    TRACE("work create=%08lx\n", (ULONG)status);
#ifdef R38_FAIL_ADD
    if (NT_SUCCESS(status)) {
        TRACE("injected add failure before D0\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }
#endif
    return status;
}

_Use_decl_annotations_
NTSTATUS Start(WDFDEVICE device, WDF_POWER_DEVICE_STATE previous)
{
    COUNTER *c = CounterOf(device);
    LONG64 gen = InterlockedIncrement64(&nextGeneration);
    UNREFERENCED_PARAMETER(previous);

    /* PnP serializes D0 transitions. No previous work survives Stop. */
    if (gen <= 0 || x_transition(&c->state, X_PREPARE, gen, 0) != X_OK)
        return STATUS_INVALID_DEVICE_STATE;
    c->ticket = gen;
    c->accepted = c->rejected = 0;
    if (x_transition(&c->state, X_PUBLISH, gen, 0) != X_OK) {
        /* No source has been queued. D0Exit is not owed on entry failure. */
        x_transition(&c->state, X_STOP, gen, 0);
        x_transition(&c->state, X_QUIESCED, gen, 0);
        x_transition(&c->state, X_RELEASE, gen, 0);
        return STATUS_INVALID_DEVICE_STATE;
    }
    TRACE("ready gen=%I64d\n", gen);
    WdfWorkItemEnqueue(c->work);
    return STATUS_SUCCESS;
}

_Use_decl_annotations_
VOID Count(WDFWORKITEM work)
{
    COUNTER *c = CounterOf(WdfWorkItemGetParentObject(work));
    const LONG64 gen = c->ticket;
    LONG64 delta;
    for (delta = 1; delta <= 10; ++delta) {
        LONG64 seq;
        int rc;
        WdfWaitLockAcquire(c->lock, NULL);
        rc = x_transition(&c->state, X_BEGIN, gen, delta);
        if (rc != X_OK) {
            ++c->rejected;
            TRACE("reject gen=%I64d rc=%d\n", gen, rc);
            WdfWaitLockRelease(c->lock);
            break;
        }
        ++c->accepted;
        seq = c->state.sequence;
        WdfWaitLockRelease(c->lock);

        /* A stop here closes admission but must allow this ticket to finish. */
        WdfWaitLockAcquire(c->lock, NULL);
        rc = x_transition(&c->state, X_FINISH, gen, seq);
        TRACE("gen=%I64d seq=%I64d delta=%I64d total=%I64d rc=%d irql=%lu\n",
              gen, seq, delta, c->state.total, rc, (ULONG)KeGetCurrentIrql());
        WdfWaitLockRelease(c->lock);
        if (rc != X_OK)
            break;
    }
}

_Use_decl_annotations_
NTSTATUS Stop(WDFDEVICE device, WDF_POWER_DEVICE_STATE target)
{
    COUNTER *c = CounterOf(device);
    LONG64 gen = c->ticket;
    int rc;
    UNREFERENCED_PARAMETER(target);
    WdfWaitLockAcquire(c->lock, NULL);
    rc = x_transition(&c->state, X_STOP, gen, 0);
    TRACE("stop gen=%I64d pending=%lu rc=%d\n", gen,
          (ULONG)(c->state.pending_delta != 0), rc);
    WdfWaitLockRelease(c->lock);

    /* One producer, no requeue. Never flush inside Count or holding the lock. */
    WdfWorkItemFlush(c->work);
    if (rc == X_OK)
        rc = x_transition(&c->state, X_QUIESCED, gen, 0);
    if (rc == X_OK)
        rc = x_transition(&c->state, X_RELEASE, gen, 0);
    TRACE("flushed gen=%I64d accepted=%lu rejected=%lu total=%I64d pending=%I64d release=%d\n",
          gen, c->accepted, c->rejected, c->state.total, c->state.pending_delta, rc);
    return rc == X_OK ? STATUS_SUCCESS : STATUS_INVALID_DEVICE_STATE;
}

_Use_decl_annotations_
VOID DestroyLock(WDFOBJECT object)
{
    UNREFERENCED_PARAMETER(object);
    TRACE("lock destroyed\n");
}

_Use_decl_annotations_
VOID DestroyWork(WDFOBJECT object)
{
    UNREFERENCED_PARAMETER(object);
    TRACE("work destroyed\n");
}

_Use_decl_annotations_
VOID DestroyDevice(WDFOBJECT object)
{
    COUNTER *c = CounterOf(object);
    TRACE("device destroyed gen=%I64d stage=%u pending=%I64d\n",
          c->state.generation, c->state.stage, c->state.pending_delta);
}

_Use_decl_annotations_
VOID Unload(WDFDRIVER driver)
{
    UNREFERENCED_PARAMETER(driver);
    TRACE("unload\n");
}

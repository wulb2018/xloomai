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
#ifdef R38_OBSERVE
    LONG64 instance;
    ULONG entries;
    KEVENT stopped;
    WDFWORKITEM wake;
#endif
} COUNTER;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(COUNTER, CounterOf)
static volatile LONG64 nextGeneration;

DRIVER_INITIALIZE DriverEntry;
EVT_WDF_DRIVER_DEVICE_ADD AddDevice;
EVT_WDF_DRIVER_UNLOAD Unload;
EVT_WDF_DEVICE_D0_ENTRY Start;
EVT_WDF_DEVICE_D0_EXIT Stop;
EVT_WDF_WORKITEM Count;
#ifdef R38_OBSERVE
static volatile LONG64 nextInstance;
EVT_WDF_WORKITEM WakeOnce;
EVT_WDF_DEVICE_RELEASE_HARDWARE ReleaseHardware;
#endif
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
#ifdef R38_OBSERVE
    power.EvtDeviceReleaseHardware = ReleaseHardware;
#endif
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
#ifdef R38_OBSERVE
    if (NT_SUCCESS(status)) {
        WDF_DEVICE_POWER_POLICY_IDLE_SETTINGS idle;
        c->instance = InterlockedIncrement64(&nextInstance);
        KeInitializeEvent(&c->stopped, NotificationEvent, FALSE);
        WDF_WORKITEM_CONFIG_INIT(&item, WakeOnce);
        item.AutomaticSerialization = FALSE;
        attr.EvtDestroyCallback = NULL;
        status = WdfWorkItemCreate(&item, &attr, &c->wake);
        if (!NT_SUCCESS(status))
            return status;
        WDF_DEVICE_POWER_POLICY_IDLE_SETTINGS_INIT(&idle, IdleCannotWakeFromS0);
        idle.DxState = PowerDeviceD3;
        idle.IdleTimeout = 1000;
        idle.Enabled = WdfTrue;
        status = WdfDeviceAssignS0IdleSettings(device, &idle);
        TRACE("observe add instance=%I64d idle=%08lx\n", c->instance, (ULONG)status);
    }
#endif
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
#ifdef R38_OBSERVE
    ++c->entries;
    TRACE("observe entry instance=%I64d index=%lu gen=%I64d previous=%u\n",
          c->instance, c->entries, gen, (unsigned int)previous);
#endif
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
#ifdef R38_OBSERVE
        if (c->entries == 1 && seq == 1) {
            LARGE_INTEGER timeout;
            NTSTATUS gate;
            timeout.QuadPart = -50000000LL;
            TRACE("observe armed gen=%I64d seq=1\n", gen);
            gate = KeWaitForSingleObject(&c->stopped, Executive, KernelMode, FALSE, &timeout);
            TRACE("observe gate gen=%I64d status=%08lx\n", gen, (ULONG)gate);
        }
#endif

        /* A stop here closes admission but must allow this ticket to finish. */
        WdfWaitLockAcquire(c->lock, NULL);
        rc = x_transition(&c->state, X_FINISH, gen, seq);
        TRACE("gen=%I64d seq=%I64d delta=%I64d total=%I64d rc=%d irql=%lu\n",
              gen, seq, delta, c->state.total, rc, (ULONG)KeGetCurrentIrql());
        WdfWaitLockRelease(c->lock);
#ifdef R38_OBSERVE
        if (c->entries == 1)
            break;
#endif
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

#ifdef R38_OBSERVE
    if (c->entries == 1)
        KeSetEvent(&c->stopped, IO_NO_INCREMENT, FALSE);
#endif
    /* One producer, no requeue. Never flush inside Count or holding the lock. */
    WdfWorkItemFlush(c->work);
#ifdef R38_OBSERVE
    if (c->entries == 1 && rc == X_OK) {
        /* Deliberately deliver a separate late callback before attesting quiet. */
        TRACE("observe late enqueue gen=%I64d\n", gen);
        WdfWorkItemEnqueue(c->work);
        WdfWorkItemFlush(c->work);
    }
#endif
    if (rc == X_OK)
        rc = x_transition(&c->state, X_QUIESCED, gen, 0);
    if (rc == X_OK)
        rc = x_transition(&c->state, X_RELEASE, gen, 0);
    TRACE("flushed gen=%I64d accepted=%lu rejected=%lu total=%I64d pending=%I64d release=%d\n",
          gen, c->accepted, c->rejected, c->state.total, c->state.pending_delta, rc);
#ifdef R38_OBSERVE
    TRACE("observe exit instance=%I64d index=%lu target=%u\n",
          c->instance, c->entries, (unsigned int)target);
    if (c->entries == 1 && target == WdfPowerDeviceD3 && rc == X_OK)
        WdfWorkItemEnqueue(c->wake);
#endif
    return rc == X_OK ? STATUS_SUCCESS : STATUS_INVALID_DEVICE_STATE;
}

#ifdef R38_OBSERVE
/* No synchronous wait for a power transition. This worker never takes the
 * counter lock and the D0 callbacks never wait for this worker. */
_Use_decl_annotations_
VOID WakeOnce(WDFWORKITEM work)
{
    WDFDEVICE device = (WDFDEVICE)WdfWorkItemGetParentObject(work);
    LARGE_INTEGER delay;
    NTSTATUS status;
    delay.QuadPart = -2500000LL;
    KeDelayExecutionThread(KernelMode, FALSE, &delay);
    status = WdfDeviceStopIdle(device, FALSE);
    TRACE("observe wake status=%08lx\n", (ULONG)status);
    if (NT_SUCCESS(status)) {
        delay.QuadPart = -10000000LL;
        KeDelayExecutionThread(KernelMode, FALSE, &delay);
        WdfDeviceResumeIdle(device);
        TRACE("observe wake balanced\n");
    }
}

_Use_decl_annotations_
NTSTATUS ReleaseHardware(WDFDEVICE device, WDFCMRESLIST translated)
{
    UNREFERENCED_PARAMETER(translated);
    WdfWorkItemFlush(CounterOf(device)->wake);
    TRACE("observe wake drained\n");
    return STATUS_SUCCESS;
}
#endif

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

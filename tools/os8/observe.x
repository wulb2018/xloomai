use std.admin
use std.devices
use std.system

/// Only synthetic service data and host-selected events.
strand Service @1 {
    need reader: admin.Inspector@1
    need writer: admin.Maintenance@1
    need reports: admin.Diagnostics@1

    /// Attempt a transition against the exact revision supplied.
    /// change: Isolated host fixture.
    tool transition(change: admin.Change) -> Result[Bool, system.SystemErr] uses fire {
        const result = fire writer.commit(change)
            compensate none
        result?
        return ok(writer.receipt(change.operation)? == some(change))
    }

    /// Read the selected state.
    tool current() -> Result[admin.State, system.SystemErr] {
        return reader.read()
    }

    /// Collect an opaque handle only.
    /// target: Current service identity.
    /// trace: Correlation number.
    /// limit: Maximum bytes.
    tool report(
        target: admin.Target,
        trace: I64,
        limit: I64,
    ) -> Result[I64, system.SystemErr] uses fire {
        const result = fire reports.collect(target: target, trace: trace, max_bytes: limit)
            compensate none
        return result
    }
}

/// Observe one private serial endpoint.
strand Serial @1 {
    need ports: devices.Ports@1
    need bus: devices.Discovery@1

    /// Read a fresh inventory.
    tool scan() -> Result[devices.Inventory, system.SystemErr] {
        return bus.scan()
    }

    /// A second exclusive open must fail until release.
    /// request: Device and endpoint to open.
    tool twice(request: devices.Access) -> Result[Bool, system.SystemErr] uses fire {
        resource first = fire ports.open(request)?
            compensate none
        const second = fire ports.open(request)
            compensate none
        ports.close(first)
        return ok(second.is_err())
    }
}

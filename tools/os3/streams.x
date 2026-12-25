use std.system
use std.time
use std.date

/// Exercise explicitly granted endpoints and a synthetic zone.
strand Probe @1 {
    need console: system.Console@1
    need clock: system.Clock@1

    /// Read one bounded fragment.
    /// hidden: Disable echo for this read.
    tool fragment(hidden: Bool) -> Result[system.ReadChunk, system.SystemErr] uses fire {
        var mode = system.InputMode.normal
        if hidden {
            set mode = system.InputMode.hidden
        }
        const part = fire console.read(len: 2, mode: mode)
            compensate none
        return part
    }

    /// Send an unstyled line to the redirected output.
    tool line() -> Result[I64, system.SystemErr] uses fire {
        const target = system.Standard.output
        const info = console.info(target)?
        if info != system.Endpoint.redirected {
            return ok(-1)
        }
        const n = fire console.write(stream: target, parts: ["中".bytes(), "\n".bytes()])
            compensate none
        return n
    }

    /// Send a single large request to a bounded pipe.
    /// data: Repeated synthetic bytes.
    tool large(data: Bytes) -> Result[I64, system.SystemErr] uses fire {
        const n = fire console.write(stream: system.Standard.output, parts: [data])
            compensate none
        return n
    }

    /// Isolate encoding of repeated transition records.
    tool count() -> Result[I64, system.SystemErr] {
        const zone = clock.zone(name: "Test/Shift", year: 2026)?
        return ok(zone.changes.len())
    }

    /// Check missing and repeated local times without consulting the wall clock.
    tool rules() -> Result[Bool, system.SystemErr] {
        const zone = clock.zone(name: "Test/Shift", year: 2026)?
        const spring = date.parse("2026-03-29 02:30:00") else {
            return ok(false)
        }
        const fall = date.parse("2026-10-25 02:30:00") else {
            return ok(false)
        }
        const gap = zone.resolve(spring) else {
            return ok(false)
        }
        const fold = zone.resolve(fall) else {
            return ok(false)
        }
        const correct = match fold {
            repeated(a, b) => b.unix_ns - a.unix_ns == 3600000000000
            _ => false
        }
        return ok(correct and gap == date.Resolution.skipped)
    }

    /// Wait against a monotonic deadline.
    tool delay() -> Result[Bool, system.SystemErr] {
        const start = clock.tick()
        const until = time.deadline(start: start, delay: 10ms) else {
            return ok(false)
        }
        clock.sleep_until(until)?
        const finish = clock.tick()
        return ok(until.remaining(finish) == some(0ms))
    }
}

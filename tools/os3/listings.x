use std.os
use std.system

/// Snapshots and notifications from one observation period.
record Batch {
    baseline: os.Listing
    first: os.Hint
    second: os.Hint
    current: os.Listing
    tail: os.Hint
}

/// Collect real snapshots for the offline diff tool.
strand Listings @1 {
    need feed: os.Changes@1
    need console: system.Console@1

    /// Take an independent snapshot after a period without a watcher.
    tool capture() -> Result[os.Listing, system.SystemErr] {
        resource w = feed.open(path: os.Relative { names: [] }, capacity: 16)?
        const result = feed.snapshot(w)
        feed.close(w)
        return result
    }

    /// Let a private writer fill a one-slot queue across a pipe barrier.
    tool batch() -> Result[Batch, system.SystemErr] uses fire {
        resource w = feed.open(path: os.Relative { names: [] }, capacity: 1)?
        const base = feed.snapshot(w)?
        const sent = fire console.write(stream: system.Standard.output, parts: ["!".bytes()])
            compensate none
        sent?
        const ack = fire console.read(len: 1, mode: system.InputMode.normal)
            compensate none
        ack?
        const first = feed.next(id: w, timeout_ms: 2000)?
        const second = feed.next(id: w, timeout_ms: 0)?
        const current = feed.snapshot(w)?
        const tail = feed.next(id: w, timeout_ms: 0)?
        feed.close(w)
        return ok(
            Batch { baseline: base, first: first, second: second, current: current, tail: tail },
        )
    }
}

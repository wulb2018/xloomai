use std.system

/// Read a private sample through the public interface.
strand Meter @1 {
    need files: system.Readers@1

    /// Read from the same object until it shrinks or until cancellation.
    /// follow: Keep waiting for a short read.
    tool probe(follow: Bool) -> Result[I64, system.SystemErr] {
        resource file = files.open("input")?
        const first = files.read(id: file, len: 2)?
        var size = first.data.len()
        if follow {
            files.set_position(id: file, start: 2)?
        }
        while follow and size == 2 {
            const part = files.read_at(id: file, start: 0, len: 2)?
            set size = part.data.len()
        }
        const position = files.position(file)?
        files.close(file)
        return ok((position * 10) + size)
    }
}

/// A single wait owned by this instance and grant.
record Pending {
    owner: system.GroupId
    source: system.ChannelId
    ticket: system.WaitId
}

/// Keep a real wait pending across other tools in the same runtime.
strand Mail @1 {
    need events: system.Events@1

    /// Start with an empty channel.
    tool begin() -> Result[Pending, system.SystemErr] {
        const owner = events.group()?
        const source = events.channel(1)?
        const deadline = events.now_ms() + 10000
        const ticket = events.select(owner: owner, sources: [source], deadline: deadline)?
        return ok(Pending { owner: owner, source: source, ticket: ticket })
    }

    /// Receive exactly one terminal result and release all three objects.
    /// pending: Identifiers returned by begin.
    /// abort: Cancel instead of sending a message.
    tool settle(pending: Pending, abort: Bool) -> Result[Bool, system.SystemErr] {
        const id = pending.ticket
        if events.take(id)? != none {
            return ok(false)
        }
        const data = "sample".bytes()
        if abort {
            if not events.cancel(id)? {
                return ok(false)
            }
        } else {
            events.send(id: pending.source, data: data)?
        }
        const result = events.take(id)?
        const unique = events.take(id).is_err()
        events.close(pending.source)?
        events.release(pending.source)?
        events.stop(pending.owner)?
        events.finish(pending.owner)?
        if abort {
            return ok(unique and result == some(system.WaitEnd.cancelled))
        }
        return ok(
            unique and result == some(system.WaitEnd.message(channel: pending.source, data: data)),
        )
    }

    /// Leave one message queued across each expiry and failed send.
    tool burst() -> Result[Bool, system.SystemErr] {
        const owner = events.group()?
        const source = events.channel(1)?
        const far = events.now_ms() + 10000
        for text in ["A", "B", "C", "D"] {
            events.send(id: source, data: text.bytes())?
            const full = match events.send(id: source, data: "overflow".bytes()) {
                err(e) => e.kind == system.ErrorKind.would_block
                ok(_) => false
            }
            const now = events.now_ms()
            const early = events.select(owner: owner, sources: [source], deadline: now)?
            if not full or events.take(early)? != some(
                system.WaitEnd.expired,
            ) or not events.take(early).is_err() {
                return ok(false)
            }
            const next = events.select(owner: owner, sources: [source], deadline: far)?
            const expected = system.WaitEnd.message(channel: source, data: text.bytes())
            if events.take(next)? != some(expected) or not events.take(next).is_err() {
                return ok(false)
            }
        }
        events.close(source)?
        const last = events.select(owner: owner, sources: [source], deadline: far)?
        const drained = events.take(last)? == some(system.WaitEnd.drained(channel: source))
        const unique = events.take(last).is_err()
        events.release(source)?
        events.stop(owner)?
        events.finish(owner)?
        return ok(drained and unique)
    }
}

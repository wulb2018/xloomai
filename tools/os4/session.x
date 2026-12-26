use std.os
use std.system

/// Results after the same session has been joined twice.
record Report {
    pid: I64
    done: os.Completion
    out: os.PipeRead
    diagnostic: os.PipeRead
    late: system.ErrorKind
}

/// Invoke only the helper selected by the local observation host.
strand Probe @1 {
    need sessions: os.Sessions@1

    /// Join before reading so that back pressure exercises the host drain.
    /// mode: Fixed fixture name.
    /// windows: Use native argument units and strict job containment.
    /// strict: Require strict containment on Linux too.
    /// prior: A previously observed process number.
    tool run(
        mode: String,
        windows: Bool,
        strict: Bool,
        prior: I64,
    ) -> Result[Option[Report], system.ProcessFailure] uses fire {
        var arg = os.OsString.linux(mode.bytes())
        if windows {
            set arg = os.wide(mode)
        }
        var tree = os.Containment.group
        if strict or windows {
            set tree = os.Containment.strict_tree
        }
        var kind = os.Transport.pipes
        var limit = 5s
        var capacity = 64
        const size = system.TerminalSize { columns: 80, rows: 24 }
        if mode == "terminal" {
            set kind = os.Transport.pty(size)
            set capacity = 65536
        }
        if mode == "tree" {
            set limit = 1500ms
        }
        const spec = os.Spawn {
            args: [arg],
            environment: [],
            directory_key: none,
            transport: kind,
            containment: tree,
            limit: limit,
            capacity: capacity,
        }
        resource child = fire sessions.open(spec)?
            compensate none
        const info = sessions.info(child) else {
            return ok(none)
        }
        var channel = os.Channel.stdout
        if sessions.info(os.SessionId(info.pid)).is_ok() {
            return ok(none)
        }
        if prior > 0 and sessions.info(os.SessionId(prior)).is_ok() {
            return ok(none)
        }
        if mode == "terminal" {
            set channel = os.Channel.terminal
            const changed = fire sessions.resize(
                id: child,
                size: system.TerminalSize { columns: 96, rows: 32 },
            )
                compensate none
            if changed.is_err() {
                return ok(none)
            }
        }
        if mode == "tree" {
            const early = sessions.join(id: child, timeout_ms: 0) else {
                return ok(none)
            }
            if not early.is_none() {
                return ok(none)
            }
        }
        const joined = sessions.join(id: child, timeout_ms: 7000) else {
            return ok(none)
        }
        const done = joined else {
            return ok(none)
        }
        const repeated = sessions.join(id: child, timeout_ms: 0) else {
            return ok(none)
        }
        if repeated != joined {
            return ok(none)
        }
        const out = sessions.read(id: child, channel: channel, len: capacity, timeout_ms: 0) else {
            return ok(none)
        }
        const diag = sessions.read(id: child, channel: channel, len: 64, timeout_ms: 0) else {
            return ok(none)
        }
        var diagnostic = diag
        if mode != "terminal" {
            if diag != os.PipeRead.eof(truncated: done.out_cut) {
                return ok(none)
            }
            const other = sessions.read(
                id: child,
                channel: os.Channel.stderr,
                len: 64,
                timeout_ms: 0,
            ) else {
                return ok(none)
            }
            set diagnostic = other
        }
        const late = fire sessions.write(id: child, data: "late".bytes())
            compensate none
        const reason = match late {
            ok(_) => system.ErrorKind.invalid_state
            err(cause) => cause.kind
        }
        sessions.close(child)
        return ok(
            some(
                Report {
                    pid: info.pid,
                    done: done,
                    out: out,
                    diagnostic: diagnostic,
                    late: reason,
                },
            ),
        )
    }
}

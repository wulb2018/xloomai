use std.ipc
use std.system

/// Observe both ends of a host-created pair and a private file.
strand Probe @1 {
    need client: ipc.Links@1
    need server: ipc.Links@1
    need views: ipc.Views@1
    need barrier: system.Console@1

    /// Only the host authenticates the principal. A message cannot replace it.
    /// backend: Native wire type.
    /// role: The first port permits connect only.
    tool roundtrip(
        backend: ipc.Backend,
        role: ipc.Role,
    ) -> Result[ipc.Peer, system.SystemErr] uses fire {
        resource a = fire client.open(backend: backend, role: role, timeout_ms: 1000)?
            compensate none
        resource b = fire server.open(backend: backend, role: ipc.Role.accept, timeout_ms: 1000)?
            compensate none
        const actual = client.peer(a)?
        const sent = fire client.send(id: a, body: "claimed-user".bytes(), timeout_ms: 1000)
            compensate none
        sent?
        const body = server.receive(id: b, timeout_ms: 1000)?
        const peer = server.peer(b)?
        const empty = fire server.send(id: b, body: "".bytes(), timeout_ms: 1000)
            compensate none
        empty?
        const reply = client.receive(id: a, timeout_ms: 1000)?
        const idle = client.receive(id: a, timeout_ms: 0)?
        server.close(b)
        const end = client.receive(id: a, timeout_ms: 1000)?
        client.close(a)
        if body != ipc.Received.message(
            body: "claimed-user".bytes(),
        ) or reply != ipc.Received.message(
            body: "".bytes(),
        ) or idle != ipc.Received.timeout or end != ipc.Received.eof or actual.principal != peer.principal {
            return ok(ipc.Peer { principal: "".bytes(), incarnation: "".bytes() })
        }
        return ok(actual)
    }

    /// Apply the reply policy to an authenticated envelope.
    /// current: Peer of the active connection.
    /// reply: Peer recorded on receipt.
    tool accepts(current: ipc.Peer, reply: ipc.Peer) -> Bool {
        return current == reply
    }

    /// Keep the reader idle until a bounded send has returned.
    /// backend: Host-owned transport for both endpoints.
    tool partial(backend: ipc.Backend) -> Result[List[system.ErrorKind], system.SystemErr] uses fire {
        resource a = fire client.open(backend: backend, role: ipc.Role.connect, timeout_ms: 1000)?
            compensate none
        resource b = fire server.open(backend: backend, role: ipc.Role.accept, timeout_ms: 1000)?
            compensate none
        var payload = "x".bytes()
        for i in 0..22 {
            set payload = Bytes.join([payload, payload])
        }
        const sent = fire client.send(id: a, body: payload, timeout_ms: 50)
            compensate none
        const write_error = match sent {
            ok(_) => system.ErrorKind.invalid_state
            err(e) => e.kind
        }
        client.close(a)
        const read_error = match server.receive(id: b, timeout_ms: 1000) {
            ok(_) => system.ErrorKind.invalid_state
            err(e) => e.kind
        }
        server.close(b)
        return ok([write_error, read_error])
    }

    /// Validate a proposed frame header before processing any body.
    /// header: Little-endian length prefix.
    tool frame(header: Bytes) -> Option[I64] {
        return ipc.frame_length(header)
    }

    /// Compare private and live views across truncation of the same object.
    tool truncate() -> Result[Bool, system.SystemErr] uses fire {
        const region = ipc.Region { offset: 1, length: 4 }
        const all = ipc.Region { offset: 0, length: 4 }
        resource frozen = fire views.open(
            source: ipc.Source.bound,
            region: region,
            rights: ipc.Rights.snapshot,
            sharing: ipc.Sharing.private_pages,
        )?
            compensate none
        resource live = fire views.open(
            source: ipc.Source.bound,
            region: region,
            rights: ipc.Rights.read,
            sharing: ipc.Sharing.shared_pages,
        )?
            compensate none
        const start = views.read(id: live, region: all)?
        const bad = views.read(id: live, region: ipc.Region { offset: 3, length: 2 }).is_err()
        const huge = views.read(
            id: live,
            region: ipc.Region { offset: 9223372036854775807, length: 2 },
        ).is_err()
        const sent = fire barrier.write(stream: system.Standard.output, parts: ["!".bytes()])
            compensate none
        sent?
        const reply = fire barrier.read(len: 1, mode: system.InputMode.normal)
            compensate none
        reply?
        const short = views.read(id: live, region: all).is_err()
        const preserved = views.read(id: frozen, region: all)?
        views.close(live)
        views.close(frozen)
        return ok(start == "bcde".bytes() and preserved == start and short and bad and huge)
    }
}

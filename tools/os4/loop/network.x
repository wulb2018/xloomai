use std.net
use std.system

/// A private host binds all peers to numeric loopback addresses.
strand Probe @1 {
    need packets: net.Udp@1
    need stream: net.Tcp@1

    /// Accept a truncated packet, reject a changed sender and check timeout.
    /// target: Permitted sender.
    /// family: Single address family.
    tool exchange(
        target: net.Endpoint,
        family: net.Family,
    ) -> Result[Bool, system.SystemErr] uses fire {
        const local = net.Endpoint { host: target.host, port: 0 }
        resource sock = fire packets.open(local: local, family: family)?
            compensate none
        const sent = fire packets.send(
            id: sock,
            target: target,
            body: "go".bytes(),
            timeout_ms: 2000,
        )
            compensate none
        sent?
        const data = packets.receive(id: sock, capacity: 3, timeout_ms: 2000)?
        if data.is_none() {
            packets.close(sock)
            return ok(false)
        }
        const next = fire packets.send(
            id: sock,
            target: target,
            body: "peer".bytes(),
            timeout_ms: 2000,
        )
            compensate none
        next?
        const changed = packets.receive(id: sock, capacity: 8, timeout_ms: 2000)
        const rejected = match changed {
            err(e) => e.kind == system.ErrorKind.permission_denied
            ok(_) => false
        }
        if not rejected {
            packets.close(sock)
            return ok(false)
        }
        const last = fire packets.send(
            id: sock,
            target: target,
            body: "zero".bytes(),
            timeout_ms: 2000,
        )
            compensate none
        last?
        const empty = packets.receive(id: sock, capacity: 8, timeout_ms: 2000)?
        if empty.is_none() {
            packets.close(sock)
            return ok(false)
        }
        const idle = packets.receive(id: sock, capacity: 8, timeout_ms: 25)?
        packets.close(sock)
        const prefix = net.Datagram {
            source: target,
            body: "abc".bytes(),
            integrity: net.Integrity.truncated,
        }
        const zero = net.Datagram {
            source: target,
            body: "".bytes(),
            integrity: net.Integrity.whole,
        }
        return ok(data == some(prefix) and rejected and empty == some(zero) and idle.is_none())
    }

    /// Only a verified local peer may receive an application byte.
    /// target: Loopback endpoint.
    /// family: Single address family.
    tool certificate(
        target: net.Endpoint,
        family: net.Family,
    ) -> Result[Bool, system.SystemErr] uses fire {
        const route = net.Route { proxy: none, tls: true }
        const request = net.TcpOpen.connect(
            target: target,
            family: family,
            route: route,
            timeout_ms: 4000,
        )
        resource conn = fire stream.open(request)?
            compensate none
        const sent = fire stream.write(id: conn, data: "!".bytes(), timeout_ms: 2000)
            compensate none
        stream.close(conn)
        return ok(sent? == 1)
    }
}

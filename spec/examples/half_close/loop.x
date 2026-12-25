use std.net
use std.system

/// 只通过本次绑定的提供方与固定回环地址交互。
strand Loop @1 {
    need transport: net.Tcp@1

    /// 主动结束发送后仍可接收对端的数据。
    tool receive() -> Result[net.StreamRead, system.SystemErr] uses fire {
        const target = net.Endpoint { host: "127.0.0.1", port: 9000 }
        const route = net.Route { proxy: none, tls: false }
        const request = net.TcpOpen.connect(
            target: target,
            family: net.Family.v4,
            route: route,
            timeout_ms: 1000,
        )
        resource sock = fire transport.open(request)?
            compensate none
        fire transport.shutdown(id: sock, side: net.Half.transmit)?
            compensate none
        const reply = transport.read(id: sock, capacity: 256, timeout_ms: 1000)
        transport.close(sock)
        return reply
    }
}

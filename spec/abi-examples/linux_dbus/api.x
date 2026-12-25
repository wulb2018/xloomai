use std.system

/// 两个总线需要独立授权。
pub choice Bus {
    session
    system_bus
}

/// 服务、对象路径和接口由宿主绑定。打开时固定唯一所有者。
pub distinct ProxyId = I64

/// 成员与签名必须和已审核的绑定相符。回答由提供方验证来源、代和序号。
pub interface Proxies @1 resource {
    fn open(bus: Bus) -> Result[ProxyId, system.SystemErr] uses fire
    fn call(
        id: ProxyId,
        member: String,
        signature: String,
        body: Bytes,
        timeout_ms: I64,
    ) -> Result[Bytes, system.SystemErr] uses fire
    fn close(id: ProxyId)
}

/// 在已放行的会话总线对端上发出一次无参数调用。
strand Peer @1 {
    need proxies: Proxies@1

    /// 只请求指定接口的 Ping，不查找任意服务。
    tool ping() -> Result[Bytes, system.SystemErr] uses fire {
        resource item = fire proxies.open(Bus.session)?
            compensate none
        const answer = fire proxies.call(
            id: item,
            member: "Ping",
            signature: "",
            body: "".bytes(),
            timeout_ms: 1000,
        )
            compensate none
        proxies.close(item)
        return answer
    }
}

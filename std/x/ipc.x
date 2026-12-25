// 仅声明受管本地端点，不向 X 暴露原始句柄或映射地址。
use std.system

/// Windows 命名管道或 Unix 域套接字。实际地址来自本次授权。
pub choice Backend {
    named_pipe
    unix_socket
}

/// 打开方式。accept 只取一个已核验的对端。
pub choice Role {
    connect
    accept
}

/// 经宿主核实的身份。标签不可用于重新打开对端。
pub record Peer {
    principal: Bytes
    incarnation: Bytes
}

/// 超时、消息（包括空消息）与无残帧的正常结束分别交付。
pub choice Received {
    message(body: Bytes)
    timeout
    eof
}

/// 已协商完整消息边界的通道。
pub distinct LinkId = I64

/// 受管通道的转交目标。宿主在转交当下复核连接仍在原代。
pub distinct Destination = I64

/// 一次转交凭据。编号不是操作系统句柄。
pub distinct Ticket = I64

/// 转交只读快照或受限视图，不能增加偏移范围或提升权限。
pub choice Rights {
    snapshot
    read
    update
}

/// 授权对象的相对范围。空范围不能打开映射。
pub record Region {
    offset: I64
    length: I64
}

/// 不做未经检查的 offset + length。
pub fn (r: Region) fits(size: I64) -> Bool {
    return r.offset >= 0 and r.length >= 0 and size >= r.offset and r.length <= size - r.offset
}

/// 按相对位置缩小范围。失败不产生可使用的子视图。
pub fn (r: Region) subrange(child: Region) -> Option[Region] {
    if not r.fits(9223372036854775807) or not child.fits(r.length) {
        return none
    }
    return some(Region { offset: r.offset + child.offset, length: child.length })
}

/// 缩权方向的纯值检查。实际转交仍需双方授权。
pub fn (r: Rights) permits(requested: Rights) -> Bool {
    return r == Rights.update or requested == Rights.snapshot or r == requested
}

/// 4 字节小端长度。帧上限为 4 MiB。
pub fn frame_length(header: Bytes) -> Option[I64] {
    if header.len() != 4 {
        return none
    }
    var n: I64 = 0
    for i in 0..4 {
        const b: I64 = widen(header.get(3 - i).unwrap_or(0))
        set n = (n * 256) + b
    }
    if n > 4194304 {
        return none
    }
    return some(n)
}

/// 端点键同时限定协议、角色和对端身份。
pub interface Links @1 resource {
    fn open(
        backend: Backend,
        role: Role,
        timeout_ms: I64,
    ) -> Result[LinkId, system.SystemErr] uses fire
    fn peer(id: LinkId) -> Result[Peer, system.SystemErr]
    fn destination(id: LinkId) -> Result[Destination, system.SystemErr]
    fn send(id: LinkId, body: Bytes, timeout_ms: I64) -> Result[Unit, system.SystemErr] uses fire
    fn receive(id: LinkId, timeout_ms: I64) -> Result[Received, system.SystemErr]
    fn take_ticket(
        id: LinkId,
        timeout_ms: I64,
    ) -> Result[Option[Ticket], system.SystemErr] uses fire
    fn close(id: LinkId)
}

/// 私有页只在本视图内可见。共享页写入需额外授权。
pub choice Sharing {
    private_pages
    shared_pages
}

/// 映射已放行的对象或领取同一调用中收到的一次凭据。
pub choice Source {
    bound
    transferred(ticket: Ticket)
}

/// 受管映射视图。
pub distinct ViewId = I64

/// 任何读写只经过复制的字节。转交目标由配对的端点键确定。
pub interface Views @1 resource {
    fn open(
        source: Source,
        region: Region,
        rights: Rights,
        sharing: Sharing,
    ) -> Result[ViewId, system.SystemErr] uses fire
    fn read(id: ViewId, region: Region) -> Result[Bytes, system.SystemErr]
    fn write(id: ViewId, offset: I64, data: Bytes) -> Result[Unit, system.SystemErr] uses fire
    fn restrict(id: ViewId, rights: Rights) -> Result[Unit, system.SystemErr] uses fire
    fn flush(id: ViewId, region: Region) -> Result[Unit, system.SystemErr] uses fire
    fn offer(
        id: ViewId,
        destination: Destination,
        region: Region,
        rights: Rights,
    ) -> Result[Unit, system.SystemErr] uses fire
    fn close(id: ViewId)
}

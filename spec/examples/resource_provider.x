// 提供方显式声明借用规则。普通接口即使有同名方法也不会自动加入。
/// 提供方为本次会话分配的编号。
pub distinct Ticket = I64

/// 一次本地计数会话。
pub interface Counters @1 resource {
    /// 申请独立的计数会话。
    fn open() -> Result[Ticket, String]
    /// 借用会话，取得当前计数。
    fn current(id: Ticket) -> Result[I64, String]
    /// 结束这次会话。
    fn close(id: Ticket)
}

/// 使用受约束的局部引用。
strand Client @1 {
    need counters: Counters@1

    /// 读取一次并关闭，保留原来的错误。
    tool sample() -> Result[I64, String] {
        resource handle = counters.open()?
        const result = counters.current(handle)
        counters.close(handle)
        return result
    }
}

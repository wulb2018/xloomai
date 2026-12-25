// 复用调用者已有的组和通道。只检查一次，没有就绪消息就撤销。
use std.system

/// 尝试取得两条消息流之一的下一项。
strand Mailbox @1 {
    need events: system.Events@1

    /// 返回本次等待的唯一结果，保留撤销前已经到达的消息。
    /// owner: 调用者建立的任务组
    /// left: 第一条消息流
    /// right: 第二条消息流
    /// deadline: 提供方本地的截止毫秒
    tool poll(
        owner: system.GroupId,
        left: system.ChannelId,
        right: system.ChannelId,
        deadline: I64,
    ) -> Result[Option[system.WaitEnd], system.SystemErr] {
        const ticket = events.select(owner: owner, sources: [left, right], deadline: deadline)?
        events.cancel(ticket)?
        return events.take(ticket)
    }
}

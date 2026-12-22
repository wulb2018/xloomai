// 从别的程序接任务：对方写好内容，把序号加一；线等序号变化，不用定时去看（spec/types.md 9.3）。

/// 别的程序开放的信箱。
membrane Inbox @1 {
    from shared "Local\\x_inbox"
    /// 每来一个任务加一。内容写好以后才加。
    field seq: U32 at 0x00 read
    /// 要做多少份。
    field count: U32 at 0x04 read
    /// 停止接任务。改了它也要把序号加一，线才会醒来看。
    field closed: Bool at 0x08 read
}

/// 数一数一共收到多少份。
strand Clerk @1 {
    need inbox: Inbox@1

    keep total: U64 = 0

    weave {
        var seen = inbox.seq
        while not inbox.closed {
            set seen = wait inbox.seq != seen
            set total = total + widen(inbox.count)
            log("第 \{seen} 个任务，累计 \{total} 份")
        }
    }

    /// 在 `limit` 之内有没有新任务。
    /// limit: 最多等多久
    tool pending(limit: Duration) -> Bool {
        return match wait inbox.seq != inbox.seq within limit {
            ok(_) => true
            err(_) => false
        }
    }
}

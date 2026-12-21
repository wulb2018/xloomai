use std.time

fn remind(delay: Duration) -> I64 {
    const start = time.monotonic()
    wait delay
    return time.to_ns(time.monotonic() - start)
}

/// 延时提醒，演示同一镜像怎样使用宿主的真实时间或虚拟时间。
strand Reminder @1 {
    weave {
        const times = together {
            first: remind(15min)
            last: remind(1h)
        }
        log("两次提醒分别经过 \{times.first} 和 \{times.last} 纳秒")
    }

    /// 读取宿主当前的 Unix 毫秒时间。
    tool now() -> I64 {
        return time.unix_ms(time.now())
    }
}

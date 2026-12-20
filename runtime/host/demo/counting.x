// xhost 演示。两个版本的计数器提供同一接口，每次只织入一个版本。

/// 可撤销的预置计数和普通加法。
interface Count @1 {
    act seed(by: I64) commutes
    fn incr(by: I64) -> I64
}

/// 按原值累加。
strand Counter @1 {
    /// 计数服务。
    give counter: Count@1
    var total: I64 = 0

    weave {
        provide counter = self
    }

    act seed(by: I64) commutes {
        forward {
            set total = total + by
        }
        backward {
            set total = total - by
        }
    }

    fn incr(by: I64) -> I64 {
        set total = total + by
        return total
    }

    /// 读取当前计数。
    tool get() -> I64 {
        return total
    }
}

/// 换线后，每单位算两次。
strand DoubleCounter @2 {
    /// 计数服务。
    give counter: Count@1
    var total: I64 = 0

    weave {
        provide counter = self
    }

    act seed(by: I64) commutes {
        forward {
            set total = total + (by * 2)
        }
        backward {
            set total = total - (by * 2)
        }
    }

    fn incr(by: I64) -> I64 {
        set total = total + (by * 2)
        return total
    }

    /// 读取当前计数。
    tool get() -> I64 {
        return total
    }
}

/// 织入时预置 1000，拆出时仅撤回预置部分。
strand Bumper @1 {
    need counter: Count@1

    weave {
        do counter.seed(by: 1000)
    }

    /// 增加计数，返回新值。
    /// by: 增量
    tool bump(by: I64) -> I64 {
        return counter.incr(by: by)
    }
}

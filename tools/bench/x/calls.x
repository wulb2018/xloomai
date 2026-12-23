/// 计数。
interface Counter @1 {
    /// 加上一个数，返回现在的和。
    fn add(amount: I64) -> I64
}

/// 被调用的线，有自己的状态。
strand Provider @1 {
    /// 计数。
    give counter: Counter@1
    var total: I64 = 0

    weave {
        provide counter = self
    }

    fn add(amount: I64) -> I64 {
        set total = (total + amount) % 1000000007
        return total
    }
}

/// 线与线之间的调用。
strand Bench @1 {
    need counter: Counter@1

    /// 返回最后的和。
    /// n: 调用几次
    tool run(n: I64) -> String {
        var last = 0
        for i in 0..n {
            set last = counter.add(i)
        }
        return "\{last}"
    }
}

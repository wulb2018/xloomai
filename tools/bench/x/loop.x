/// 从 x 出发，偶数除以 2，奇数乘 3 加 1，走几步到 1。
fn steps(x: I64) -> I64 {
    var v = x
    var count = 0
    while v != 1 {
        if v % 2 == 0 {
            set v = v / 2
        } else {
            set v = (v * 3) + 1
        }
        set count = count + 1
    }
    return count
}

/// 整数循环：1 到 n 里哪个数的步数最多。
strand Bench @1 {
    /// 返回那个数和它的步数。
    /// n: 到几为止
    tool run(n: I64) -> String {
        var best = 0
        var at = 0
        for x in 1..=n {
            const s = steps(x)
            if s > best {
                set best = s
                set at = x
            }
        }
        return "\{at} \{best}"
    }
}

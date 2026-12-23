fn is_prime(x: I64) -> Bool {
    if x < 2 {
        return false
    }
    var d = 2
    while d * d <= x {
        if x % d == 0 {
            return false
        }
        set d = d + 1
    }
    return true
}

fn count(part: I64, n: I64) -> I64 {
    var c = 0
    var x = part
    while x <= n {
        if is_prime(x) {
            set c = c + 1
        }
        set x = x + 8
    }
    return c
}

/// 并行：八项同时数素数。
strand Bench @1 {
    /// n 以内有几个素数。
    /// n: 到几为止
    tool run(n: I64) -> String {
        const parts = [0, 1, 2, 3, 4, 5, 6, 7]
        const counts = together for p in parts limit 8 {
            count(part: p, n: n)
        }
        return "\{counts.sum()}"
    }
}

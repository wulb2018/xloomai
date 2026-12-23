fn fib(n: I64) -> I64 {
    if n < 2 {
        return n
    }
    return fib(n - 1) + fib(n - 2)
}

/// 递归调用。
strand Bench @1 {
    /// 第 n 个斐波那契数。
    /// n: 第几个
    tool run(n: I64) -> String {
        return "\{fib(n)}"
    }
}

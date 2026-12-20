use evalpack.math

/// 跨模块。
strand App @1 {
    weave {
    }

    /// 调用另一个模块的函数。
    tool cross() -> I64 {
        return math.twice(n: 6)
    }
}

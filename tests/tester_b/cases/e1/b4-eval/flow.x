// case: if while for 的工具算出确定结果
// stage: lower
// expect: ok
/// 控制流。
strand Eval @1 {
    weave {
    }

    /// while 与 for。
    tool flow() -> I64 {
        var n: I64 = 0
        var i: I64 = 0
        while i < 3 {
            set n = n + i
            set i = i + 1
        }
        for k in 1..4 {
            set n = n + k
        }
        if n == 9 {
            return n
        }
        return 0
    }
}

// case: 比较和布尔的工具算出确定结果
// stage: lower
// expect: ok
/// 比较和布尔。
strand Eval @1 {
    weave {
    }

    /// 比较与 and / not。
    tool logic() -> I64 {
        if (2 > 1) and not false {
            return 1
        }
        return 0
    }
}

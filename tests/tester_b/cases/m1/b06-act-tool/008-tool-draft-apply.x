// case: 工具里可以有一个 draft 和一个 apply
// stage: syntax
// expect: ok
/// 一条线。
strand Demo @1 {
    /// 写成给定值。
    tool reset(next: I64) {
        draft {
            return next
        }
        apply(result) {
            return result
        }
    }
}

// case: 只有 apply 没有 draft
// stage: syntax
// expect: error X0406 @ 7
/// 一条线。
strand Demo @1 {
    /// 直接提交。
    tool reset(next: I64) {
        apply(result) {
            return result
        }
    }
}

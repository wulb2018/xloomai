// case: 工具可以只有 draft，没有 apply
// stage: syntax
// expect: ok
/// 一条线。
strand Demo @1 {
    /// 只出草稿。
    tool preview(next: I64) {
        draft {
            return next
        }
    }
}

// case: draft 不能嵌在工具的子块里
// stage: syntax
// expect: error X0403 @ 9
/// 一条线。
strand Demo @1 {
    /// 嵌套草稿。
    tool reset(next: I64) {
        if ready {
            draft {
                return next
            }
        }
    }
}

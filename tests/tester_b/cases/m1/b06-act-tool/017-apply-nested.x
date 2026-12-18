// case: apply 不能嵌在工具的子块里
// stage: syntax
// expect: error X0403 @ 9
/// 一条线。
strand Demo @1 {
    /// 嵌套提交。
    tool reset(next: I64) {
        if ready {
            apply(result) {
                return result
            }
        }
    }
}

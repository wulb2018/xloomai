// case: 工具里 apply 不能出现两次
// stage: syntax
// expect: error X0406 @ 7
/// 一条线。
strand Demo @1 {
    /// 两个提交。
    tool reset(next: I64) {
        draft {
            return next
        }
        apply(result) {
            return result
        }
        apply(result) {
            return result
        }
    }
}

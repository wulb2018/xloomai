// case: 工具里 draft 不能出现两次
// stage: syntax
// expect: error X0406 @ 7
/// 一条线。
strand Demo @1 {
    /// 两个草稿。
    tool reset(next: I64) {
        draft {
            return next
        }
        draft {
            return next
        }
    }
}

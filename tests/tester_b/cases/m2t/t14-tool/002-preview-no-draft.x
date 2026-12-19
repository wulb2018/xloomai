// case: 返回 Preview 的工具要有 draft 和 apply
// stage: types
// expect: error X0407 @ 10
/// 盒子。
strand Box @1 {
    weave {
    }

    /// 亮一点。
    tool brighten() -> Preview[I64] {
        draft {
            return 1
        }
    }
}

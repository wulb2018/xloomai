// case: 有 draft 的工具必须返回 Preview
// stage: types
// expect: error X0407 @ 10
/// 盒子。
strand Box @1 {
    weave {
    }

    /// 亮一点。
    tool brighten() -> I64 {
        draft {
            return 1
        }
        apply(result) {
            log("\{result}")
        }
    }
}

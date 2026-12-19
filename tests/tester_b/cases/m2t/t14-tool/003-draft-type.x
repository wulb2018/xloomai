// case: draft 交出的类型要和 Preview 里的类型一致
// stage: types
// expect: error X0320 @ 12
/// 盒子。
strand Box @1 {
    weave {
    }

    /// 亮一点。
    tool brighten() -> Preview[I64] {
        draft {
            return "no"
        }
        apply(result) {
            log("\{result}")
        }
    }
}

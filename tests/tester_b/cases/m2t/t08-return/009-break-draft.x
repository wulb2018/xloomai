// case: draft 里不能 break
// stage: types
// expect: error X0342 @ 12
/// 盒子。
strand Box @1 {
    weave {
    }

    /// 亮一点。
    tool brighten() -> Preview[I64] {
        draft {
            break
            return 1
        }
        apply(result) {
            log("\{result}")
        }
    }
}

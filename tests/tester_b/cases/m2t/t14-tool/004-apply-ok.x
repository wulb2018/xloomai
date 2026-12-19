// case: apply 的参数就是草稿的类型
// stage: types
// expect: ok
/// 盒子。
strand Box @1 {
    weave {
    }

    /// 亮一点。
    tool brighten() -> Preview[I64] {
        draft {
            return 1
        }
        apply(result) {
            log("\{result}")
        }
    }
}

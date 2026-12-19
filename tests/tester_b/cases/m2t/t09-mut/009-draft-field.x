// case: draft 里不能改线的字段
// stage: types
// expect: error X0712 @ 14
/// 盒子。
strand Box @1 {
    var n: I64 = 0

    weave {
    }

    /// 改一下。
    tool tweak() -> Preview[I64] {
        draft {
            set n = 1
            return n
        }
        apply(result) {
            log("\{result}")
        }
    }
}

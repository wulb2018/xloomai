// case: draft 里的问号不受返回类型限制
// stage: types
// expect: ok
/// 盒子。
strand Box @1 {
    weave {
    }

    /// 读一个数。
    tool read_one() -> Preview[I64] {
        draft {
            const r: Result[I64, RangeErr] = ok(1)
            return r?
        }
        apply(result) {
            log("\{result}")
        }
    }
}

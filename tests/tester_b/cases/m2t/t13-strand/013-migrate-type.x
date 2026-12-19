// case: migrate 的返回类型和 keep 不符
// stage: types
// expect: error X0320 @ 9
/// 盒子。
strand Box @1 {
    keep n: I64 = 0

    migrate from I64 @0 as old {
        return "no"
    }

    weave {
    }
}

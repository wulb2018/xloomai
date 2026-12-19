// case: migrate 返回 keep 的当前类型
// stage: types
// expect: ok
/// 盒子。
strand Box @1 {
    keep n: I64 = 0

    migrate from I64 @0 as old {
        return 1
    }

    weave {
    }
}

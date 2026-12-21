// case: migrate 返回 keep 的当前类型
// stage: types
// expect: ok
/// 盒子。
strand Box @1 {
    keep n: I64 = 0

    migrate n from I32 as old {
        return widen(old)
    }

    weave {
    }
}

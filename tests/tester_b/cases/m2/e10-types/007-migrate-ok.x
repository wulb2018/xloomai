// case: migrate from 的旧版本不检查版本号
// stage: names
// expect: ok
/// 状态。
record State @2 {
    value: I64
}

/// 盒子。
strand Box @1 {
    keep state: State @2 = State { value: 0 }

    migrate from State @1 as old {
        return State { value: old.value }
    }
}

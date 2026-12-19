// case: migrate 的绑定没用到不报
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
        log("migrated")
    }
}

// case: migrate from 的旧版本不检查版本号
// stage: names
// expect: ok
/// 旧状态。
record OldState {
    value: I32
}

/// 状态。
record State {
    value: I64
}

/// 盒子。
strand Box @1 {
    keep state: State = State { value: 0 }

    migrate state from OldState as old {
        return State { value: widen(old.value) }
    }
}

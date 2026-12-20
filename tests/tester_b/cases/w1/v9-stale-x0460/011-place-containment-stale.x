// case: 读整个记录 state、等待、写子字段 state.value 报警告 X0460
// stage: types
// expect: warning X0460 @ 16
record St {
    hits: I64
    value: I64
}

/// 线。
strand S @1 {
    var st: St = St { hits: 0, value: 0 }

    fn f() {
        const old = st
        wait 10ms
        set st.value = old.value + 1
    }
}
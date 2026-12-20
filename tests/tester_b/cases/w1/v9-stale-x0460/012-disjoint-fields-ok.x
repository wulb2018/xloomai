// case: 读 st.hits、等待、写不相交的子字段 st.value 不报 X0460
// stage: types
// expect: ok
record St {
    hits: I64
    value: I64
}

/// 线。
strand S @1 {
    var st: St = St { hits: 0, value: 0 }

    fn f() {
        const h = st.hits
        wait 10ms
        set st.value = h + 1
    }
}
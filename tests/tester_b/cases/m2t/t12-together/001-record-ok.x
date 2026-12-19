// case: 固定几项的 together 按名字取
// stage: types
// expect: ok
fn f() -> I64 {
    const r = together {
        a: 1
        b: 2
    }
    return r.a + r.b
}

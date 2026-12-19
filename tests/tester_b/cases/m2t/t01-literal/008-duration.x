// case: 带单位的时间是 Duration
// stage: types
// expect: ok
fn f() -> Bool {
    const a = 8s
    const b = 100ms
    return a > b
}

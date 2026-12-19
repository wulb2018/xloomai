// case: 局部名字在声明之前不可见
// stage: names
// expect: error X0170 @ 5
fn f() -> I64 {
    const a = n
    const n = 1
    return n + a
}

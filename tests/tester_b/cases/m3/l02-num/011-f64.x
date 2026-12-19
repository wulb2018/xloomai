// case: F64 的运算和比较
// stage: lower
// expect: ok
fn f(a: F64, b: F64) -> Bool {
    const s = a + b
    const d = a - b
    const p = a * b
    const q = a / b
    return s > d and p >= q and a != b
}

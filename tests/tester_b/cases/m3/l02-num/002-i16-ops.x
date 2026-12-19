// case: I16 的加减乘除、取余和比较
// stage: lower
// expect: ok
fn f(a: I16, b: I16) -> Bool {
    const s = a + b
    const d = a - b
    const p = a * b
    const q = a / b
    const r = a % b
    return s == d or p == q or r == a or a < b or a <= b or a > b or a >= b or a != b
}

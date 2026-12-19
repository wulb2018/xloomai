// case: 没有要求时整数字面量是 I64
// stage: types
// expect: ok
fn f() -> I64 {
    const n = 42
    return n
}

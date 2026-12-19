// case: 整数字面量可以给小数
// stage: types
// expect: ok
fn f() -> F64 {
    const n: F64 = 3
    return n
}

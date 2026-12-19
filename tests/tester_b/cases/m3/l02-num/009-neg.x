// case: 有符号整数和小数可以取负
// stage: lower
// expect: ok
fn f(n: I32, x: F64) -> Bool {
    return -n < 0 and -x < 0.0
}

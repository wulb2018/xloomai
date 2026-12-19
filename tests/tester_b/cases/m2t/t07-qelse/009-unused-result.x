// case: 语句的 Result 没有处理
// stage: types
// expect: error X0353 @ 9
fn g() -> Result[I64, RangeErr] {
    return ok(1)
}

fn f() {
    g()
}

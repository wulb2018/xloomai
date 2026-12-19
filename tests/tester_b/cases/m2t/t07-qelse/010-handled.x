// case: 用 match 写明不在乎失败
// stage: types
// expect: ok
fn g() -> Result[I64, RangeErr] {
    return ok(1)
}

fn f() {
    match g() {
        ok(n) => log("\{n}")
        err(_) => {}
    }
}

// case: return 后面还有代码
// stage: lower
// expect: ok
fn f() -> I64 {
    return 1
    log("no")
}

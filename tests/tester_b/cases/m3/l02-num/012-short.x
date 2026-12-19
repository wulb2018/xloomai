// case: and、or 的右边有调用也能降级
// stage: lower
// expect: ok
fn yes() -> Bool {
    log("y")
    return true
}

fn f() -> Bool {
    return (false and yes()) or (true or yes()) or not false
}

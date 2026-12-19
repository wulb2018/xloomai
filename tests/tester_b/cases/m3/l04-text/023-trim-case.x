// case: trim、upper、lower 能降级
// stage: lower
// expect: ok
fn f() -> Bool {
    const s = " Hi ".trim()
    return s.upper() == "HI" and s.lower() == "hi"
}

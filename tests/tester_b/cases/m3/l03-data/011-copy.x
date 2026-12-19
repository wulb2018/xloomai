// case: copy 能降级
// stage: lower
// expect: ok
fn f() -> String {
    const s = "hi"
    return copy(s)
}

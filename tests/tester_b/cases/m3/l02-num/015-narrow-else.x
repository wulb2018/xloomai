// case: narrow 的 Result 用 else 处理
// stage: lower
// expect: ok
fn f(n: I64) -> U8 {
    const small = narrow[U8](n) else {
        return 0
    }
    return small
}

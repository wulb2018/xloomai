// case: 返回 Option 的函数里用问号
// stage: lower
// expect: ok
fn first(xs: List[I64]) -> Option[I64] {
    const n = xs.first()?
    return some(n)
}

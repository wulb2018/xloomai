// case: 下标读取
// stage: lower
// expect: ok
fn f() -> I64 {
    const xs: List[I64] = [4, 5]
    return xs[0] + xs[1]
}

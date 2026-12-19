// case: 嵌套的列表
// stage: lower
// expect: ok
fn f() -> I64 {
    const xs: List[List[I64]] = [[1, 2], [3]]
    return xs[0][1] + xs[1][0]
}

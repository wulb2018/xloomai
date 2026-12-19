// case: 下标写入
// stage: lower
// expect: ok
fn f() -> I64 {
    var xs: List[I64] = [1, 2]
    set xs[1] = 9
    return xs[1]
}

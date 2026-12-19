// case: lambda 可以作为内置方法的参数
// stage: types
// expect: ok
fn f() -> I64 {
    const xs: List[I64] = [1, 2]
    const ys = xs.map(|x| x + 1)
    return ys.len()
}

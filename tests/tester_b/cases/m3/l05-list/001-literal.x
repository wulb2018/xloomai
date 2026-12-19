// case: 列表字面量
// stage: lower
// expect: ok
fn f() -> I64 {
    const xs: List[I64] = [1, 2, 3]
    return xs.len()
}

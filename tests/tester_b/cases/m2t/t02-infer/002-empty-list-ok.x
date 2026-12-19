// case: 空列表写了期望的类型
// stage: types
// expect: ok
fn f() -> List[I64] {
    const xs: List[I64] = []
    return xs
}

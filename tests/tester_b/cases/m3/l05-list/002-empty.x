// case: 有类型的空列表
// stage: lower
// expect: ok
fn f() -> Bool {
    const xs: List[I64] = []
    return xs.is_empty()
}

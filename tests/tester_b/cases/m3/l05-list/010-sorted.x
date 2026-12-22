// case: List.sorted 降级成功
// stage: lower
// expect: ok
fn f() -> List[I64] {
    const xs: List[I64] = [2, 1]
    return xs.sorted()
}

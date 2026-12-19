// case: List.sorted 还不支持降级
// stage: lower
// expect: error X1101 @ 6
fn f() -> List[I64] {
    const xs: List[I64] = [2, 1]
    return xs.sorted()
}

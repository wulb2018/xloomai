// case: sorted 要求元素能比较大小
// stage: types
// expect: error X0360 @ 6
fn f() -> List[Bool] {
    const xs: List[Bool] = [true, false]
    return xs.sorted()
}

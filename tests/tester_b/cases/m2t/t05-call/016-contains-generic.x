// case: contains 要求元素能比较相等
// stage: types
// expect: error X0360 @ 5
fn has[T](xs: List[T], item: T) -> Bool {
    return xs.contains(item: item)
}

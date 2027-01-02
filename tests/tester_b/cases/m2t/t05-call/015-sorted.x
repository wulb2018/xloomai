// case: sorted 要求元素能比较大小（Map 不可排序）
// stage: types
// expect: error X0360 @ 6
fn f() -> List[Map[String, I64]] {
    const xs: List[Map[String, I64]] = [Map.new()]
    return xs.sorted()
}

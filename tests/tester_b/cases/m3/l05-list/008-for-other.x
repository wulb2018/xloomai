// case: 在 for 里改另一个列表
// stage: lower
// expect: ok
fn f() -> I64 {
    const src: List[I64] = [1, 2]
    var dst: List[I64] = []
    for x in src {
        dst.push(item: x)
    }
    return dst.len()
}

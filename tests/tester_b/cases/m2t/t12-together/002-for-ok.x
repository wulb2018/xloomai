// case: together for 得到列表
// stage: types
// expect: ok
fn f(xs: List[I64]) -> List[I64] {
    return together for x in xs limit 2 {
        x + 1
    }
}

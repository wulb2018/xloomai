// case: 只有一条分支 return 时另一条走到结尾
// stage: types
// expect: error X0340 @ 4
fn f(b: Bool) -> I64 {
    if b {
        return 1
    }
}

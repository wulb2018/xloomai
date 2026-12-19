// case: keep 的初始值不能是 together
// stage: syntax
// expect: error X0028 @ 6
/// 一条线。
strand Panel @1 {
    keep saved: I64 = together {
        left: 1
    }
}

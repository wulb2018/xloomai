// case: 线的字段初始值不能是 together
// stage: syntax
// expect: error X0028 @ 6
/// 一条线。
strand Panel @1 {
    var x: I64 = together {
        left: 1
    }
}

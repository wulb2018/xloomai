// case: 类型名字不存在
// stage: names
// expect: error X0170 @ 4
fn f(x: Missing) -> I64 {
    return 1
}

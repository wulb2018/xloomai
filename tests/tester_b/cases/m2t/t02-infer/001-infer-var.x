// case: 不写类型时取初始值的类型
// stage: types
// expect: ok
fn f() -> I64 {
    const n = 7
    var m = n
    return m
}

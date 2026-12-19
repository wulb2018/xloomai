// case: 没有返回类型却 return 了值
// stage: types
// expect: error X0320 @ 5
fn f() {
    return 1
}

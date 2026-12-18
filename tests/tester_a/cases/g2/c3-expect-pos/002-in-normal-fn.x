// case: 普通函数里写 expect 报 X0027
// stage: syntax
// expect: error X0027 @ 5
fn f() {
    expect true
}
// case: 浮点数后跟不认识的单位报错 X0005
// stage: syntax
// expect: error X0005 @ 5
fn f() {
    const a = 1.5sec
}
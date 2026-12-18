// case: 单独出现的 ! 报错 X0001
// stage: syntax
// expect: error X0001 @ 5
fn f() {
    const a = !true
}
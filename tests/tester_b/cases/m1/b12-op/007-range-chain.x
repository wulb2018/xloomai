// case: 范围不能连写
// stage: syntax
// expect: error X0302 @ 5
fn f() {
    const x = 0..5..9
}

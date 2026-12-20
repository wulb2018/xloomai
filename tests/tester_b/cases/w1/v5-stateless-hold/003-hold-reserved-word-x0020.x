// case: hold 是保留字不能当名字用，报 X0020
// stage: syntax
// expect: error X0020 @ 5
fn f() {
    const hold = 1
}
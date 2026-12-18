// case: set 的左边不能是调用
// stage: syntax
// expect: error X0020 @ 5
fn f() {
    set f() = 1
}

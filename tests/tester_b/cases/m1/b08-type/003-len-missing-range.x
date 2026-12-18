// case: len 后面必须是范围
// stage: syntax
// expect: error X0020 @ 4
fn f(name: String len 1) {
}

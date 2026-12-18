// case: require 不能写在 trial 外面
// stage: syntax
// expect: error X0404 @ 5
fn f() {
    require ready
}

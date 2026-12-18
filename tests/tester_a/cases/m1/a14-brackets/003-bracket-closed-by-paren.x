// case: 用 ) 关闭 [ 报错 X0013
// stage: syntax
// expect: error X0013 @ 5
fn f() {
    const a = [1)
}
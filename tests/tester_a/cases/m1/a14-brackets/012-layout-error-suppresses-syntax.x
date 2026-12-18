// case: 有布局错误时不再报语法错误
// stage: syntax
// expect: error X0012 @ 5
fn f() {
  const a = 1
    const match = 2
}
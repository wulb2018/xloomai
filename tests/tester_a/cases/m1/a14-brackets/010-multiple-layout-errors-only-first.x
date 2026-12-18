// case: 一个文件有多处布局错误时只报第一个
// stage: syntax
// expect: error X0012 @ 5
fn f() {
  const a = 1
      const b = 2
}
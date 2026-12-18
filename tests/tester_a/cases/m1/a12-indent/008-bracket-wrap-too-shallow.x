// case: 方括号内折行缩进比所在块浅报错 X0012
// stage: syntax
// expect: error X0012 @ 6
fn f() {
    const xs = [
  1
    ]
}
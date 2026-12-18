// case: 续接行 compensate 没有比所在块多缩进报错 X0012
// stage: syntax
// expect: error X0012 @ 6
fn f() uses fire {
    fire send("hi")
    compensate none
}
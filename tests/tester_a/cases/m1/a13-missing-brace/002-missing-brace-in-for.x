// case: for 块漏写 }，后续函数在顶层缩进时报错 X0012
// stage: syntax
// expect: error X0012 @ 7
fn f() {
    for i in 0..5 {
        log("\{i}")
}
fn g() {
}
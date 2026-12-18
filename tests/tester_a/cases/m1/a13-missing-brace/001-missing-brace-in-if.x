// case: if 块漏写 }，后续语句缩进退回时报错 X0012
// stage: syntax
// expect: error X0012 @ 7
fn f(x: Bool) {
    if x {
        log("a")
    log("after")
}
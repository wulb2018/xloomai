// case: match 块漏写 } 时报错 X0012
// stage: syntax
// expect: error X0012 @ 7
fn f(x: I64) {
    match x {
        1 => log("one")
    log("after")
}
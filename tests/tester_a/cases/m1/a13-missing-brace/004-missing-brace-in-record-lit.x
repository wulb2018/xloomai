// case: 多行记录字面量漏写 } 时报错 X0012
// stage: syntax
// expect: error X0012 @ 8
fn f() {
    const p = Point {
        x: 1,
        y: 2,
    log("after")
}
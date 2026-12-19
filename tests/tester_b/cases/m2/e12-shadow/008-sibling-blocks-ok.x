// case: 两个不嵌套的块可以各自用同名局部名字
// stage: names
// expect: ok
fn f() {
    if true {
        const n = 1
        log("\{n}")
    }
    if false {
        const n = 2
        log("\{n}")
    }
}

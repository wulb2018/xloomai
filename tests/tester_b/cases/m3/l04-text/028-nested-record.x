// case: 插值写出嵌套的记录
// stage: lower
// expect: ok
record Inner {
    x: I64
}

record Outer {
    inner: Inner
}

fn f() {
    const o = Outer { inner: Inner { x: 1 } }
    log("\{o}")
}

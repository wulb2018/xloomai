// case: 插值写出嵌套的选择
// stage: lower
// expect: ok
choice Inner {
    n(v: I64)
}

choice Outer {
    wrap(inner: Inner)
}

fn f() {
    const o = Outer.wrap(inner: Inner.n(v: 1))
    log("\{o}")
}

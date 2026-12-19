// case: together 的一项没写名字
// stage: syntax
// expect: error X0020 @ 6
fn f() {
    const r = together {
        1
    }
}

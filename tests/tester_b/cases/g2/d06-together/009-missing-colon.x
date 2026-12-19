// case: together 的一项少了冒号
// stage: syntax
// expect: error X0020 @ 6
fn f() {
    const r = together {
        left 1
    }
}

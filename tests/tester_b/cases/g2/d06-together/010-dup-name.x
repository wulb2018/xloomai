// case: together 两项同名
// stage: syntax
// expect: error X0431 @ 7
fn f() {
    const r = together {
        left: 1
        left: 2
    }
}

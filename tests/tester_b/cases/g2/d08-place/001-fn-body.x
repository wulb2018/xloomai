// case: together 可以写在函数体里
// stage: syntax
// expect: ok
fn f() {
    const r = together {
        left: 1
    }
}

// case: together 的项写到冒号就断了，要报错而不是崩溃
// stage: syntax
// expect: error X0020 @ 6
fn f() {
    const r = together {
        left:
    }
}

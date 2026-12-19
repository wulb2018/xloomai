// case: together 可以单独作为一条语句
// stage: syntax
// expect: ok
fn f() {
    together {
        left: 1
        right: 2
    }
}

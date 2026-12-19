// case: together 可以嵌套
// stage: syntax
// expect: ok
fn f() {
    const r = together {
        outer: together {
            inner: 1
        }
    }
}

// case: together 的一项可以是括号里换行的调用
// stage: syntax
// expect: ok
fn f() {
    const r = together {
        value: call(
            1
        )
    }
}

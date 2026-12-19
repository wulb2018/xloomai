// case: together 的一项可以是 do
// stage: syntax
// expect: ok
fn f() {
    const r = together {
        layer: do f()
    }
}

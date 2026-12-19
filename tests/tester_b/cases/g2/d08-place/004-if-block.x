// case: together 可以写在 if 块里
// stage: syntax
// expect: ok
fn f(ready: Bool) {
    if ready {
        const r = together {
            left: 1
        }
    }
}

// case: together 的一项可以是 pay within
// stage: syntax
// expect: ok
fn f() {
    const r = together {
        answer: pay f() within 2000tok, 8s
    }
}

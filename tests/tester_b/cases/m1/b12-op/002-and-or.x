// case: and 和 or 混用
// stage: syntax
// expect: error X0301 @ 5
fn f(a: Bool, b: Bool, c: Bool) {
    const x = a and b or c
}

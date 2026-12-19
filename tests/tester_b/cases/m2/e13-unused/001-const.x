// case: 没用到的局部 const
// stage: names
// expect: error X0174 @ 5
fn f() {
    const a = 1
}

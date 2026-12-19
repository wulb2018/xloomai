// case: together 空块
// stage: syntax
// expect: error X0020 @ 5
fn f() {
    const r = together {}
}

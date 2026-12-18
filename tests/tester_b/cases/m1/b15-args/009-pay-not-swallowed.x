// case: pay 的预算列表不会把后面的具名参数吃掉
// stage: syntax
// expect: ok
fn f() {
    g(a: pay h() within 1s, 2000tok, b: 2)
}

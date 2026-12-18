// case: 调用、字段、下标和问号可以串成一条链
// stage: syntax
// expect: ok
fn f() {
    const v = a.b(x).c[0]?
    return v
}

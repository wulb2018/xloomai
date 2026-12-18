// case: lambda 的主体可以是 match
// stage: syntax
// expect: ok
fn f() {
    const g = |x| match x {
        empty => 0
        other => 1
    }
    return g
}

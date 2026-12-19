// case: 带 Eq 约束的比较
// stage: lower
// expect: ok
fn same[T: Eq](a: T, b: T) -> Bool {
    return a == b
}

fn f() -> Bool {
    return same(a: 1, b: 1)
}

// case: 写了 Eq 就可以比较
// stage: types
// expect: ok
fn same[T: Eq](a: T, b: T) -> Bool {
    return a == b
}

fn f() -> Bool {
    return same(a: 1, b: 2)
}

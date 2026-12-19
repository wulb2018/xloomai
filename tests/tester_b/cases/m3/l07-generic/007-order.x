// case: 带 Order 约束的比较
// stage: lower
// expect: ok
fn less[T: Order](a: T, b: T) -> Bool {
    return a < b
}

fn f() -> Bool {
    return less(a: "a", b: "b")
}

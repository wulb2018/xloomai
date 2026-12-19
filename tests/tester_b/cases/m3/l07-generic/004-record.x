// case: 泛型记录和它的方法
// stage: lower
// expect: ok
record Box[T] {
    value: T
}

fn (b: Box[T]) get() -> T {
    return b.value
}

fn f() -> I64 {
    const b: Box[I64] = Box { value: 3 }
    return b.get()
}

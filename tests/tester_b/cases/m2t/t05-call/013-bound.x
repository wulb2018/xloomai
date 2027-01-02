// case: 实际类型不满足 Order 约束（Map 不可比较大小）
// stage: types
// expect: error X0360 @ 10
fn bigger[T: Order](a: T, b: T) -> Bool {
    return a > b
}

fn f() -> Bool {
    const m: Map[String, I64] = Map.new()
    return bigger(a: m, b: m)
}

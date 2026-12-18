// case: 泛型约束可以是 Eq、Order、Hash，并用 + 组合
// stage: syntax
// expect: ok
fn same[T: Eq + Order + Hash](value: T) -> T {
    return value
}

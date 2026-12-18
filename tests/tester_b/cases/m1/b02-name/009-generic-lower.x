// case: 泛型参数必须是 UpperCamel
// stage: syntax
// expect: error X0101 @ 4
fn id[t: Eq](value: I64) -> I64 {
    return value
}

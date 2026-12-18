// case: 联合、泛型、view、版本和范围限制
// stage: syntax
// expect: ok
fn f(
    a: A | B | C,
    b: Result[A, B],
    c: Result[List[I64], ReadErr | ParseErr],
    d: view Snapshot[Gray8],
    e: Canvas@2,
    g: Canvas @2,
    h: U8 in 1..=128,
    i: I64 in -5..5,
    j: F64 in -1.5..=2.5,
    k: String len 1..=64,
) {
}

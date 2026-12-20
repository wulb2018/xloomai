// case: lambda 里写 together 报 X0442
// stage: types
// expect: error X0442 @ 5
fn run(xs: List[I64]) -> List[I64] {
    return xs.map(|x| together {
        a: x + 1
    }.a)
}
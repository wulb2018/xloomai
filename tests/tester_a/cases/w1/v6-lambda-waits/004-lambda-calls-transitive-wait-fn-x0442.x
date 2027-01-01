// case: lambda 间接调用会等待的顶层函数报 X0442
// stage: types
// expect: error X0442 @ 14
fn slow(x: I64) -> I64 {
    wait 10ms
    return x + 1
}

fn helper(x: I64) -> I64 {
    return slow(x)
}

fn run(xs: List[I64]) -> List[I64] {
    return xs.map(|x| helper(x))
}
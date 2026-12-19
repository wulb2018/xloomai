// case: map、filter、any、all 带 lambda
// stage: lower
// expect: ok
fn f() -> Bool {
    const xs: List[I64] = [1, 2, 3]
    const ys = xs.map(|x| x * 2)
    const zs = ys.filter(|x| x > 2)
    return zs.any(|x| x == 4) and zs.all(|x| x > 0)
}

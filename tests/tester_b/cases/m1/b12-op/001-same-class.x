// case: 同一类运算可以连写，取负后再乘也可以
// stage: syntax
// expect: ok
fn f(a: I64, b: I64, c: I64, p: Bool, q: Bool) {
    const sum = a - b + c
    const prod = a * b / c % 2
    const flags = p and q and p
    const either = p or q or p
    const neg = -a * b
    const flipped = not not p
}

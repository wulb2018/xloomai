// case: 加括号后，混用和连写都允许
// stage: syntax
// expect: ok
fn f(a: I64, b: I64, c: I64, p: Bool, q: Bool, r: Bool) {
    const flags = (p and q) or r
    const sum = a + (b * c)
    const flipped = not (a == b)
    const ordered = (a < b) and (b < c)
    const nested = (a < b) < c
}

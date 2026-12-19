// case: match 选择
// stage: lower
// expect: ok
choice Shape {
    empty
    dot(n: I64)
}

fn f(s: Shape) -> I64 {
    match s {
        empty => {
            return 0
        }
        dot(n) => {
            return n
        }
    }
}

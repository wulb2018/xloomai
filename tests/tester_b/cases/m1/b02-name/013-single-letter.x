// case: 单个大写字母可以做类型名，单个小写字母可以做值名
// stage: syntax
// expect: ok
record T {
    n: I64
}

fn f(a: T) -> I64 {
    const b = a
    return b.n
}

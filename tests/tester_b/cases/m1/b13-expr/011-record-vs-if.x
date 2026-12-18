// case: snake_case 名字后面的大括号是块，不是记录字面量
// stage: syntax
// expect: ok
fn f(ready: Bool) -> I64 {
    if ready {
        return 1
    }
    const theme = Theme { color: 1 }
    return 0
}

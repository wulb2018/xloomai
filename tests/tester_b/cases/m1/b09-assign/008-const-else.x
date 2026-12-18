// case: 函数体里的 const 可以带 else
// stage: syntax
// expect: ok
fn f() -> I64 {
    const first = names.get(0) else {
        return 0
    }
    return first
}

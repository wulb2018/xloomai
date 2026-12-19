// case: names 阶段不报类型错误
// stage: names
// expect: ok
fn f() -> U8 {
    const n: U8 = 300
    return n
}

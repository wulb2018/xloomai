// case: 返回 Unit 的函数里不能用问号
// stage: types
// expect: error X0352 @ 6
fn f() {
    const o: Option[I64] = some(1)
    const n = o?
    log("\{n}")
}

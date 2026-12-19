// case: 有返回类型却可能走到结尾
// stage: types
// expect: error X0340 @ 4
fn f() -> I64 {
    const n = 1
    log("\{n}")
}

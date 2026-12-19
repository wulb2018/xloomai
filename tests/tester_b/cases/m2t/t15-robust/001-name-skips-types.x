// case: 有名字错误时不做类型检查
// stage: types
// expect: error X0170 @ 7
fn f() -> I64 {
    const n: U8 = 300
    log("\{n}")
    return missing
}

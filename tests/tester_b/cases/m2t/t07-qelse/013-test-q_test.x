// case: test 里的问号不受返回类型限制
// stage: types
// expect: ok
fn parse(text: String) -> Result[I64, RangeErr] {
    log(text)
    return ok(1)
}

test "问号在测试里不受限制" {
    const n = parse(text: "1")?
    expect n == 1
}

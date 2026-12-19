// case: 测试文件里的函数
// stage: lower
// expect: ok
fn helper() -> I64 {
    return 1
}

test "helper 能算" {
    expect helper() == 1
}

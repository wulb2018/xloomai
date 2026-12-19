fn secret() -> I64 {
    return 7
}

test "测试文件里的函数" {
    expect secret() == 7
}

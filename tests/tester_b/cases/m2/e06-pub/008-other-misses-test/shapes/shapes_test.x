fn secret() -> I64 {
    return 7
}

test "别的模块看不见" {
    expect secret() == 7
}

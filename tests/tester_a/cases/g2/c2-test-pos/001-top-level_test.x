// case: _test.x 顶层写 test 块和普通声明（record/fn/strand）均合法
// stage: syntax
// expect: ok
record Point {
    x: I64
    y: I64
}

fn add(a: I64, b: I64) -> I64 {
    return a + b
}

/// 辅助线。
strand Helper @1 {
    fn ping() -> I64 {
        return 1
    }
}

test "基本加法" {
    expect add(a: 1, b: 2) == 3
}
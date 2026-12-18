// case: 测试体支持普通语句、方法调用、?、多种 expect 表达式，以及可选文档注释
// stage: syntax
// expect: ok
/// 可选的测试文档注释。
test "完整测试体" {
    const base = 10
    var sum = 0
    for i in 0..3 {
        set sum = sum + i
    }
    const v = load()?
    if sum > 0 {
        expect sum == 3 and base > 0
    }
    expect v.is_ready()
}

test "无文档注释的测试" {
    expect check_ok(1)
}
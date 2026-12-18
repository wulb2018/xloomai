// case: 上下文词 limit 可以用作常量、变量、函数、参数、字段与选择分支名
// stage: syntax
// expect: ok
record Quota {
    limit: I64
}

choice Mode {
    limit(n: I64)
    unlimited
}

fn limit(limit: I64) -> I64 {
    const a = limit
    var b = a
    set b = b + 1
    return b
}
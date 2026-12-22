// case: 002-comments-everywhere
// stage: fmt
// expect: ok
//// 四斜杠是普通注释

/// 注释全位置保留。
fn keep_comments( // 开括号后
    a: I64, // 参数后
    // 参数间
    b: I64 // 关括号前
) -> I64 { // 大括号后
    const xs = [
        // 列表开头
        1, // 项一
        2 // 项二
        // 列表结尾
    ]
    fire mail.send(to: "a")
    // compensate 之前的注释
    compensate mail.recall(id: it)
    return a + b + xs[0]
}
// 文件结尾注释

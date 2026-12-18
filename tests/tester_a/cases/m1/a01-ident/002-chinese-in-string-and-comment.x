// case: 字符串、字符与注释中的中文不报错
// stage: syntax
// expect: ok
/// 中文文档注释。
fn greet() -> String {
    // 中文普通注释
    const c = '中'
    const s = "你好，世界"
    return s
}
// case: 普通注释行尾与独占一行、//// 作为普通注释、/// 独占一行
// stage: syntax
// expect: ok
//// 四个斜杠是普通注释
/// 合法的文档注释。
fn commented() -> I64 {
    const a = 1 // 行尾普通注释
    const b = 2 //// 行尾四个斜杠也是普通注释
    return a + b
}
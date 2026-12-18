// case: 合法的缩进层级、续接行、括号折行与普通注释任意缩进
// stage: syntax
// expect: ok
fn ok_indent(a: Bool, b: Bool) uses fire {
// 普通注释不检查缩进
  // 2 空格普通注释也不检查
    if a {
        if b {
            fire send(
                to: "u",
                body: "hi",
            )
                compensate none
                after quiet
        }
    }
}
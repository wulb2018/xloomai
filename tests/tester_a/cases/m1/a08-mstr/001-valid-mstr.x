// case: 多行字符串基本用法与原样保留（不处理转义与插值）
// stage: syntax
// expect: ok
fn mstr() -> String {
    const single =
        \\only one line
    const raw =
        \\line 1 \n \q \{not_interp}
        \\line 2 "quotes"
    return raw
}
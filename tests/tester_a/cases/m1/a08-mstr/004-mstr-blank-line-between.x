// case: 多行字符串中间夹空行时的行为
// stage: syntax
// expect: error X0020 @ 8
fn f() {
    const s =
        \\line 1

        \\line 2
}
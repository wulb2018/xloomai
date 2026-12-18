// case: 缩进过深（8 空格而非 4 空格）报错 X0012
// stage: syntax
// expect: error X0012 @ 5
fn f() {
        const a = 1
}
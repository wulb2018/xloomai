// case: 折行后的两个位置参数仍然要写名字
// stage: syntax
// expect: error X0201 @ 6
fn f() {
    a.shift(
        1.0,
        2.0
    )
}

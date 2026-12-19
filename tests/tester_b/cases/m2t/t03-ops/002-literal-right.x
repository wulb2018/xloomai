// case: 右边的字面量也跟着左边
// stage: types
// expect: ok
fn f(a: U8) -> U8 {
    return a + 1
}

// case: 装得下的整数可以给 U8
// stage: types
// expect: ok
fn f() -> U8 {
    const n: U8 = 200
    return n
}

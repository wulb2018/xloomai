// case: 整数 match 没有兜底
// stage: types
// expect: error X0310 @ 5
fn f(n: I64) -> I64 {
    match n {
        0 => {
            return 0
        }
    }
}

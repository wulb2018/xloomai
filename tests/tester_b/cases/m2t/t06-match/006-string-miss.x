// case: 字符串 match 没有兜底
// stage: types
// expect: error X0310 @ 5
fn f(s: String) -> I64 {
    match s {
        "a" => {
            return 1
        }
    }
}

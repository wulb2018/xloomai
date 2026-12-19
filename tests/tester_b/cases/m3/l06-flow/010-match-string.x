// case: match 字符串
// stage: lower
// expect: ok
fn f(s: String) -> I64 {
    match s {
        "a" => {
            return 1
        }
        _ => {
            return 0
        }
    }
}

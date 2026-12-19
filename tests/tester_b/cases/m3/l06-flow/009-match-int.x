// case: match 整数
// stage: lower
// expect: ok
fn f(n: I64) -> I64 {
    match n {
        0 => {
            return 0
        }
        _ => {
            return 1
        }
    }
}

// case: 嵌套的模式
// stage: lower
// expect: ok
fn f(o: Option[Result[I64, RangeErr]]) -> I64 {
    match o {
        some(ok(n)) => {
            return n
        }
        some(err(_)) => {
            return -1
        }
        none => {
            return 0
        }
    }
}

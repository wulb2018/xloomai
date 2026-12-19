// case: match Result
// stage: lower
// expect: ok
fn f(r: Result[I64, RangeErr]) -> I64 {
    match r {
        ok(n) => {
            return n
        }
        err(_) => {
            return 0
        }
    }
}

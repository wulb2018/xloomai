// case: Result 漏了 err
// stage: types
// expect: error X0310 @ 5
fn f(r: Result[I64, RangeErr]) -> I64 {
    match r {
        ok(n) => {
            return n
        }
    }
}

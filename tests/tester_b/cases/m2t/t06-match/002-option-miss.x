// case: Option 漏了 none
// stage: types
// expect: error X0310 @ 5
fn f(o: Option[I64]) -> I64 {
    match o {
        some(n) => {
            return n
        }
    }
}

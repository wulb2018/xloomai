// case: match Option
// stage: lower
// expect: ok
fn f(o: Option[I64]) -> I64 {
    match o {
        some(n) => {
            return n
        }
        none => {
            return 0
        }
    }
}

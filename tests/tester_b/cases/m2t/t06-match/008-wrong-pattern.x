// case: 模式和被匹配的类型对不上
// stage: types
// expect: error X0311 @ 6
fn f(o: Option[I64]) -> I64 {
    match o {
        ok(n) => {
            return n
        }
        none => {
            return 0
        }
    }
}

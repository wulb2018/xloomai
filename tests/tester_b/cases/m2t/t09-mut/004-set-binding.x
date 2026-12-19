// case: 不能 set 匹配绑定
// stage: types
// expect: error X0712 @ 7
fn f(o: Option[I64]) {
    match o {
        some(n) => {
            set n = 1
            log("\{n}")
        }
        none => {}
    }
}

// case: 线里不带接收者的普通函数不报错
// stage: syntax
// expect: ok
/// 一条线。
strand Demo @1 {
    fn helper(n: I64) -> I64 {
        return n
    }
}

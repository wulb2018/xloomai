// case: 局部名字与线的成员同名
// stage: names
// expect: error X0173 @ 9
/// 计数器。
strand Counter @1 {
    var n: I64 = 0

    fn read() -> I64 {
        const n = 1
        return n
    }
}

// case: 线的成员能找到
// stage: names
// expect: ok
/// 计数器。
strand Counter @1 {
    var n: I64 = 0

    fn read() -> I64 {
        return n
    }
}

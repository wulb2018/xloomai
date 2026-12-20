// case: 经由局部名字传递且调用修改接收者的方法 push 报警告 X0460
// stage: types
// expect: warning X0460 @ 12
/// 线。
strand S @1 {
    var items: List[I64] = []

    fn f() {
        const a = items.len()
        const b = a + 1
        wait 10ms
        items.push(b)
    }
}
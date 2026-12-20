// case: 等待之后重新读字段再写不报 X0460
// stage: types
// expect: ok
/// 线。
strand S @1 {
    var count: I64 = 0

    fn f() {
        const old = count
        log("\{old}")
        wait 10ms
        set count = count + 1
    }
}
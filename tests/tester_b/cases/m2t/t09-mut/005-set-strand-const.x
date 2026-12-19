// case: 不能 set 线的 const
// stage: types
// expect: error X0712 @ 12
/// 盒子。
strand Box @1 {
    const n: I64 = 1

    weave {
    }

    fn bump() {
        set n = 2
        log("\{n}")
    }
}

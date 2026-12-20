// case: together 项经由多层调用 set 了线的字段报 X0430
// stage: types
// expect: error X0430 @ 19
/// 线。
strand Mutator @1 {
    var count: I64 = 0

    fn do_set() -> I64 {
        set count = count + 1
        return count
    }

    fn wrap() -> I64 {
        return do_set()
    }

    fn run() -> I64 {
        const r = together {
            a: wrap()
            b: 1
        }
        return r.a + r.b
    }
}
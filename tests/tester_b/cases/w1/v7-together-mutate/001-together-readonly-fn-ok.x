// case: together 项调用只读字段的线 fn 不报 X0430
// stage: types
// expect: ok
/// 线。
strand Reader @1 {
    var count: I64 = 10

    fn get_count() -> I64 {
        return count
    }

    fn run() -> I64 {
        const r = together {
            a: get_count()
            b: get_count()
        }
        return r.a + r.b
    }
}
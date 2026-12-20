// case: together 项调用修改线列表字段的 fn（push）报 X0430
// stage: types
// expect: error X0430 @ 15
/// 线。
strand ListMut @1 {
    var items: List[I64] = []

    fn append_one() -> I64 {
        items.push(1)
        return items.len()
    }

    fn run() -> I64 {
        const r = together {
            a: append_one()
            b: 0
        }
        return r.a + r.b
    }
}
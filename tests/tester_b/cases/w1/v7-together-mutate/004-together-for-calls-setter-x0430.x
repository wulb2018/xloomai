// case: together for 项调用修改线字段的 fn 报 X0430
// stage: types
// expect: error X0430 @ 15
/// 线。
strand ForMut @1 {
    var total: I64 = 0

    fn add(x: I64) -> I64 {
        set total = total + x
        return total
    }

    fn run(xs: List[I64]) -> List[I64] {
        return together for x in xs {
            add(x)
        }
    }
}
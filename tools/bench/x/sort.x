/// 排序：整数，再按字段排记录。
record Item {
    key: I64
    id: I64
}

/// 排序。
strand Bench @1 {
    /// 返回两次排序结果的校验值。
    /// n: 几个
    tool run(n: I64) -> String {
        var xs: List[I64] = []
        var items: List[Item] = []
        var x = 1
        for i in 0..n {
            set x = ((x * 1103515245) + 12345) % 2147483648
            xs.push(x)
            items.push(Item { key: x % 1000, id: i })
        }
        var a = 0
        for v in xs.sorted() {
            set a = ((a * 31) + v) % 1000000007
        }
        var b = 0
        for v in items.sorted_by(|it| it.key) {
            set b = ((b * 31) + v.id) % 1000000007
        }
        return "\{a} \{b}"
    }
}

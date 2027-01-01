use std.json

/// 一条记录。
record Item {
    id: I64
    name: String
    price: F64
    tags: List[String]
    note: Option[String]
}

/// JSON：编码成文字，再解码回来。
strand Bench @1 {
    /// 返回解码出的条数、编号的和、价钱的和。
    /// n: 几条
    tool run(n: I64) -> String {
        var items: List[Item] = []
        for i in 0..n {
            const note = match i % 3 == 0 {
                true => some("第 \{i} 条的“备注”\n")
                false => none
            }
            const price = narrow[F64](i % 1000).unwrap_or(0.0) / 4.0
            items.push(
                Item {
                    id: i,
                    name: "item \{i}",
                    price: price,
                    tags: ["a", "b\{i % 10}"],
                    note: note,
                },
            )
        }
        const body = json.encode(items)
        const back = json.decode[List[Item]](body) else {
            return "cannot decode"
        }
        var ids = 0
        var prices = 0.0
        for it in back {
            set ids = ids + it.id
            set prices = prices + it.price
        }
        return "\{back.len()} \{ids} \{prices}"
    }
}

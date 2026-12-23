// 传出去、留下来的值不跟着原来的位置变（types.md 7.2）。

record Point {
    x: I64
}

record Bag {
    items: List[I64]
}

/// 把另一个袋子里的东西倒进来，最后放上它有几个。
fn (var b: Bag) pour(other: Bag) {
    for x in other.items {
        b.items.push(x)
    }
    b.items.push(other.items.len())
}

/// 把一个列表加进来。
fn (var b: Bag) add_all(xs: List[I64]) {
    for x in xs {
        b.items.push(x)
    }
}

/// 两个列表接起来有多长。
fn both(a: List[I64], b: I64) -> I64 {
    return (a.len() * 100) + b
}

/// 数一数。
interface Slow @1 {
    /// 等一会儿再数。
    fn count(xs: List[I64]) -> I64
}

/// 慢慢数。
strand Slower @1 {
    /// 慢慢数。
    give slow: Slow@1

    weave {
        provide slow = self
    }

    fn count(xs: List[I64]) -> I64 {
        wait 400ms
        return xs.len()
    }
}

/// 字段在调用中途改变。
strand Holder @1 {
    need slow: Slow@1
    var items: List[I64] = [1, 2, 3]
    var name: String = "old"
    var at: Point = Point { x: 1 }
    var rows: List[List[I64]] = [[1], [2]]
    var table: Map[String, List[I64]] = Map.new()

    fn grow() -> I64 {
        items.push(9)
        return items.len()
    }

    fn list_arg(a: List[I64]) -> I64 {
        items.push(9)
        return a.len()
    }

    fn deeper(a: List[I64]) -> I64 {
        grow()
        return a.len()
    }

    fn text_arg(a: String) -> String {
        set name = copy("longer name")
        return a
    }

    fn rec_arg(a: Point) -> I64 {
        set at = Point { x: 7 }
        return a.x
    }

    fn add_row() -> I64 {
        rows.push(copy([0]))
        rows.push(copy([0]))
        rows.push(copy([0]))
        rows.push(copy([0]))
        rows.push(copy([0]))
        return 5
    }

    /// 参数是字段，被调用的函数改了它。
    tool as_argument() -> String {
        const a = list_arg(items)
        const b = deeper(items)
        const c = text_arg(name)
        const d = rec_arg(at)
        return "\{a} \{b} \{c} \{d}"
    }

    /// 后面的参数、右边的运算改了前面的。
    tool in_order() -> String {
        const a = both(a: items, b: grow())
        const same = items == [1, 2, 3, 9, grow()]
        const n = items.map(|x| x + grow()).len()
        return "\{a} \{same} \{n}"
    }

    /// 参数里的函数让列表换了地方，新的一项还是加进了原来那一行。
    tool moved() -> String {
        rows[0].push(add_row())
        return "\{rows[0]} \{rows.len()}"
    }

    /// 映射里取出来的，留下以后不变。
    tool from_map() -> String {
        table.insert(key: copy("a"), value: copy([1]))
        const before = table.get("a").unwrap_or([])
        table.insert(key: copy("a"), value: copy([1, 2]))
        const later = table.get("a").unwrap_or([])
        return "\{before} \{later}"
    }

    /// 一边遍历一边加。
    tool walk() -> String {
        var n = 0
        for x in items {
            grow()
            set n = n + x
        }
        return "\{n} \{items.len()}"
    }

    /// 等的时候别的调用来加。
    tool wait_it() -> I64 {
        return slow.count(items)
    }

    /// 加一项。
    tool add() -> I64 {
        return grow()
    }

    /// 同时做几件事，每件拿到的都是原来的。
    tool parallel() -> String {
        const ns = together for x in items {
            slow.count(items) + x
        }
        return "\{ns}"
    }
}

test "字段当参数，函数里改了字段" {
    const s = weave Slower
    const h = weave Holder
    expect h.as_argument() == "3 4 old 1"
    expect s.slow.count([]) == 0
}

test "后面的参数改了前面的" {
    const s = weave Slower
    const h = weave Holder
    expect h.in_order() == "304 false 5"
    expect s.slow.count([]) == 0
}

test "参数让接收者换了地方" {
    const s = weave Slower
    const h = weave Holder
    expect h.moved() == "[1, 5] 7"
    expect h.from_map() == "[1] [1, 2]"
    expect s.slow.count([]) == 0
}

test "遍历的是开始时的列表" {
    const s = weave Slower
    const h = weave Holder
    expect h.walk() == "6 6"
    var xs = [1, 2]
    for x in xs {
        xs.push(x)
    }
    expect xs == [1, 2, 1, 2]
    expect s.slow.count([]) == 0
}

test "等的时候别的调用改了字段" {
    const s = weave Slower
    const h = weave Holder
    const r = together {
        n: h.wait_it()
        m: h.add()
    }
    expect r.n == 3
    expect r.m == 4
    expect h.parallel() == "[5, 6, 7, 13]"
    expect s.slow.count([]) == 0
}

test "match 的结果是单独的一份" {
    var xs = [1, 2, 3]
    const n = xs.len()
    var c = match n {
        0 => [0]
        _ => xs
    }
    c.push(9)
    expect xs == [1, 2, 3]
    expect c == [1, 2, 3, 9]
    const ys = [1]
    var d = match n {
        3 => ys
        _ => []
    }
    d.push(2)
    expect ys == [1]
    var e = match n {
        3 => Bag { items: ys }
        _ => Bag { items: [] }
    }
    e.items.push(2)
    expect ys == [1]
}

test "unwrap_or 的结果是单独的一份" {
    var xs = [[1], [2]]
    const head = xs.first().unwrap_or([])
    xs[0].push(5)
    expect head == [1]
    var spare = [7]
    const none_yet: Option[List[I64]] = none
    const got = none_yet.unwrap_or(spare)
    spare.push(8)
    expect got == [7]
}

test "接收者和参数是同一个" {
    var b = Bag { items: [1, 2] }
    b.pour(b)
    expect b.items == [1, 2, 1, 2, 2]
    b.add_all(b.items)
    expect b.items.len() == 10
    var bags = [Bag { items: [1] }]
    bags[0].pour(bags[0])
    expect bags[0].items == [1, 1, 1]
}

test "together 的结果互不影响" {
    const ys = [1]
    const t = together {
        a: ys
        b: ys
    }
    var ta = t.a
    ta.push(3)
    expect ys == [1]
    expect t.b == [1]
}

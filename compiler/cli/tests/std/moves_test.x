// 少复制以后，留下来的值仍然互不影响（types.md 7.2）。

record Bag {
    name: String
    items: List[I64]
}

record Tree {
    kids: List[Tree]
}

fn fresh_list(n: I64) -> List[I64] {
    var xs: List[I64] = []
    for i in 0..n {
        xs.push(i)
    }
    return xs
}

fn same(xs: List[I64]) -> List[I64] {
    return xs
}

/// 有时是新的，有时是参数。
fn either(xs: List[I64], make: Bool) -> List[I64] {
    if make {
        return [7]
    }
    return xs
}

fn through_const(xs: List[I64]) -> List[I64] {
    const a = xs
    return a
}

fn twice(n: I64) -> List[List[I64]] {
    const row = fresh_list(n)
    return [row, row]
}

fn once_each(n: I64) -> Bag {
    const items = fresh_list(n)
    return Bag { name: "袋", items: items }
}

fn part(n: I64) -> List[I64] {
    var b = once_each(n)
    b.items.push(100)
    return b.items
}

fn both_parts(n: I64) -> List[List[I64]] {
    var b = once_each(n)
    return [b.items, b.items]
}

fn popped(n: I64) -> Option[I64] {
    var rows = [fresh_list(n), [5]]
    return rows[1].pop()
}

fn popped_row(n: I64) -> Option[List[I64]] {
    var rows = [fresh_list(n), [5]]
    return rows.pop()
}

fn picked(n: I64, spare: List[I64]) -> List[I64] {
    return match n {
        0 => spare
        1 => fresh_list(2)
        _ => []
    }
}

fn kept_in_loop(n: I64) -> List[List[I64]] {
    var out: List[List[I64]] = []
    const base = fresh_list(1)
    for i in 0..n {
        const row = fresh_list(i)
        out.push(base)
        out.push(row)
    }
    return out
}

fn early(n: I64) -> List[I64] {
    var xs: List[I64] = []
    for i in 0..100 {
        xs.push(i)
        if i == n {
            return xs
        }
    }
    return []
}

fn may_fail(n: I64) -> Result[List[I64], String] {
    if n < 0 {
        return err("负数")
    }
    return ok(fresh_list(n))
}

fn passes_on(n: I64) -> Result[Bag, String] {
    const xs = may_fail(n)?
    return ok(Bag { name: "袋", items: xs })
}

fn build(depth: I64) -> Tree {
    if depth == 0 {
        return Tree { kids: [] }
    }
    return Tree { kids: [build(depth - 1), build(depth - 1)] }
}

fn size(t: Tree) -> I64 {
    var n = 1
    for k in t.kids {
        set n = n + size(k)
    }
    return n
}

fn slow_list(n: I64) -> List[I64] {
    var xs = fresh_list(n)
    wait 10ms
    xs.push(50)
    return xs
}

/// 字段交出去以后再改。
strand Shelf @1 {
    var items: List[I64] = [1, 2]
    var bag: Bag = Bag { name: "架", items: [1] }

    fn all() -> List[I64] {
        return items
    }

    fn inner() -> List[I64] {
        return bag.items
    }

    fn whole() -> Bag {
        return bag
    }

    /// 拿到的不跟着字段变，改拿到的也不影响字段。
    tool check() -> String {
        var a = all()
        var b = inner()
        var c = whole()
        items.push(3)
        bag.items.push(2)
        a.push(10)
        b.push(20)
        c.items.push(30)
        return "\{a} \{b} \{c.items} \{items} \{bag.items}"
    }

    /// 存进字段的，和局部的互不影响。
    tool store() -> String {
        const made = fresh_list(2)
        set items = copy(made)
        items.push(9)
        var xs = slow_list(1)
        xs.push(60)
        return "\{items} \{xs}"
    }
}

test "参数原样返回，改了不影响原来的" {
    const xs = [1, 2]
    var a = same(xs)
    var b = either(xs: xs, make: false)
    var c = through_const(xs)
    var d = picked(n: 0, spare: xs)
    a.push(3)
    b.push(3)
    c.push(3)
    d.push(3)
    expect xs == [1, 2]
    expect a == [1, 2, 3]
    expect b == [1, 2, 3]
    expect c == [1, 2, 3]
    expect d == [1, 2, 3]
}

test "同一个名字用两次，是两份" {
    var rows = twice(1)
    rows[0].push(5)
    expect rows == [[0, 5], [0]]
    var parts = both_parts(1)
    parts[1].push(5)
    expect parts == [[0], [0, 5]]
    var out = kept_in_loop(2)
    out[0].push(8)
    out[3].push(8)
    expect out == [[0, 8], [], [0], [0, 8]]
}

test "只用一次的直接交出去" {
    expect once_each(2).items == [0, 1]
    expect part(1) == [0, 100]
    expect popped(3) == some(5)
    expect popped_row(3) == some([5])
    expect picked(n: 1, spare: []) == [0, 1]
    expect early(2) == [0, 1, 2]
    expect early(200) == []
    expect size(build(5)) == 63
}

test "隔着问号交出去" {
    const b = passes_on(2)?
    expect b.items == [0, 1]
    expect passes_on(-1).is_err()
}

test "线的字段" {
    const s = weave Shelf
    expect s.check() == "[1, 2, 10] [1, 20] [1, 30] [1, 2, 3] [1, 2]"
    expect s.store() == "[0, 1, 9] [0, 50, 60]"
}

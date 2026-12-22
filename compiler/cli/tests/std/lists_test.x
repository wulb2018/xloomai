use std.random

distinct Yuan = I64

record Item {
    name: String
    amount: I64
    tags: List[String]
}

fn item(name: String, amount: I64) -> Item {
    return Item { name: name, amount: amount, tags: [name] }
}

fn items() -> List[Item] {
    return [
        item(name: "茶", amount: 30),
        item(name: "米", amount: 12),
        item(name: "盐", amount: 30),
        item(name: "油", amount: 5),
    ]
}

fn names(xs: List[Item]) -> List[String] {
    return xs.map(|x| x.name)
}

test "找" {
    const xs = items()
    expect map_name(xs.find(|x| x.amount == 30)) == "茶"
    expect xs.find(|x| x.amount > 99).is_none()
    expect xs.position(|x| x.name == "盐") == some(2)
    expect xs.position(|x| x.name == "糖") == none
    expect xs.count(|x| x.amount == 30) == 2
    const empty: List[I64] = []
    expect empty.find(
        |x| x == 0,
    ) == none and empty.position(|x| x == 0) == none and empty.count(|x| x == 0) == 0
}

fn map_name(o: Option[Item]) -> String {
    return match o {
        some(i) => i.name
        none => ""
    }
}

test "取前几项" {
    const xs = [1, 2, 3, 4]
    expect xs.take(2) == [1, 2] and xs.skip(3) == [4]
    expect xs.take(-1) == [] and xs.skip(-1) == xs and xs.take(9) == xs and xs.skip(9) == []
    expect names(items().skip(1).take(2)) == ["米", "盐"]
}

test "按字段排序，相等的保持先后" {
    const xs = items()
    expect names(xs.sorted_by(|x| x.amount)) == ["油", "米", "茶", "盐"]
    expect names(xs.sorted_by(|x| -x.amount)) == ["茶", "盐", "米", "油"]
    expect names(xs.sorted_by(|x| x.name).sorted_by(|x| x.amount)) == ["油", "米", "盐", "茶"]
    expect names(xs) == ["茶", "米", "盐", "油"]
    expect ["bb", "a", "ccc"].sorted_by(|s| s.len()) == ["a", "bb", "ccc"]
}

test "最大最小" {
    expect [3, 1, 2].min() == some(1) and [3, 1, 2].max() == some(3)
    expect ["b", "a"].min() == some("a") and [1.5, 2.5].max() == some(2.5)
    const xs = items()
    expect map_name(xs.max_by(|x| x.amount)) == "茶" and map_name(xs.min_by(|x| x.amount)) == "油"
    const empty: List[String] = []
    expect empty.min() == none and empty.max_by(|s| s.len()) == none
}

test "合计" {
    expect items().map(|x| x.amount).sum() == 77
    expect [0.5, 0.25].sum() == 0.75 and [2s, 500ms].sum() == 2500ms
    const small: List[U8] = [200, 55]
    expect small.sum() == 255
    const money: List[Yuan] = [Yuan(3), Yuan(4)]
    expect money.sum() == Yuan(7)
    const empty: List[I64] = []
    expect empty.sum() == 0
}

test "分组，键按第一次出现的先后" {
    const groups = items().group_by(|x| x.amount)
    expect groups.keys() == [30, 12, 5]
    expect names(groups.get(30).unwrap_or([])) == ["茶", "盐"]
    const words = ["ab", "c", "de", "f"].group_by(|w| w.len())
    expect words.get(1) == some(["c", "f"]) and words.get(2) == some(["ab", "de"])
    const many = range_list(1000).group_by(|n| n % 7)
    expect many.len() == 7 and many.values().map(|g| g.len()).sum() == 1000
}

fn range_list(n: I64) -> List[I64] {
    var out: List[I64] = []
    for i in 0..n {
        out.push(i)
    }
    return out
}

test "接起来，逐项合并" {
    expect items().flat_map(|x| x.tags) == ["茶", "米", "盐", "油"]
    expect [1, 2, 3].flat_map(|n| range_list(n)) == [0, 0, 1, 0, 1, 2]
    expect [1, 2, 3].fold(start: 10, f: |sum, n| sum + n) == 16
    expect items().fold(start: "", f: |s, x| "\{s}\{x.name}") == "茶米盐油"
    const pairs = [1, 2].fold(
        start: item(name: "空", amount: 0),
        f: |a, n| item(name: a.name, amount: a.amount + n),
    )
    expect pairs.amount == 3 and pairs.tags == ["空"]
}

test "得到的列表和原来的互不影响" {
    var xs = items()
    var top = xs.sorted_by(|x| x.amount).take(1)
    top[0].tags.push("改了")
    const groups = xs.group_by(|x| x.amount)
    xs[0].tags.push("也改了")
    xs.clear()
    expect top[0].tags == ["油", "改了"]
    expect groups.get(30).unwrap_or([]).flat_map(|x| x.tags) == ["茶", "盐"]
}

test "循环里、lambda 里再用" {
    var total = 0
    for n in 1..=3 {
        const g = range_list(n * 4).group_by(|x| x % n)
        const flat = range_list(n).flat_map(|x| range_list(x))
        set total = total + (g.len() * 100) + flat.len()
    }
    expect total == 604
    const rows = [[3, 1], [2, 9], [0]]
    expect rows.sorted_by(|r| r.max().unwrap_or(0)) == [[0], [3, 1], [2, 9]]
    expect rows.map(|r| r.sorted_by(|x| -x)) == [[3, 1], [9, 2], [0]]
}

test "随机的列表，和逐步算的一样" {
    var r = random.seeded(7)
    for turn in 0..30 {
        var xs: List[I64] = []
        for i in 0..turn * 3 {
            xs.push(r.int(lo: 0, hi: 20))
        }
        const s = xs.sorted_by(|x| x)
        expect s == xs.sorted() and s.first() == xs.min() and s.last() == xs.max()
        var sum = 0
        for x in xs {
            set sum = sum + x
        }
        expect xs.sum() == sum and xs.fold(start: 0, f: |a, x| a + x) == sum
        expect xs.count(|x| x > 9) == xs.filter(|x| x > 9).len()
    }
}

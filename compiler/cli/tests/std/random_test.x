use std.random

const least: I64 = -9223372036854775807 - 1
const most: I64 = 9223372036854775807

test "算法不变" {
    // MRG32k3a 的参考值：六个数全是 12345 时，第一个输出是 0.127011122046577。
    var r = random.Random { a: 12345, b: 12345, c: 12345, d: 12345, e: 12345, f: 12345 }
    expect r.int(lo: 0, hi: 4294967086) == 545508589
    // 同一个种子的结果以后也不能变，别人可能拿种子当存档。
    var s = random.seeded(2026)
    expect [
        s.int(lo: 1, hi: 6),
        s.int(lo: 1, hi: 6),
        s.int(lo: 1, hi: 6),
        s.int(lo: 1, hi: 6),
    ] == [6, 2, 4, 1]
    expect s.float() == 0.6138494202035815
    expect s.int(lo: least, hi: most) == 8204777082006892054
    expect s.shuffle([1, 2, 3, 4, 5, 6, 7, 8]) == [4, 1, 8, 3, 2, 5, 6, 7]
    expect s.pick(["a", "b", "c"]) == some("c")
}

test "范围" {
    var r = random.seeded(-1)
    var seen: List[I64] = []
    for i in 0..200 {
        const n = r.int(lo: -1, hi: 2)
        expect n >= -1 and n <= 2
        if not seen.contains(n) {
            seen.push(n)
        }
        const f = r.float()
        expect f >= 0.0 and f < 1.0
        const big = r.int(lo: most - 5_000_000_000, hi: most)
        expect big >= most - 5_000_000_000
        const wide = r.int(lo: least, hi: 0)
        expect wide <= 0
    }
    expect seen.sorted() == [-1, 0, 1, 2]
    expect r.int(lo: 7, hi: 7) == 7
    expect r.int(lo: least, hi: least) == least
    expect r.int(lo: most, hi: most) == most
}

test "同一个种子得到同一串数" {
    var a = random.seeded(5)
    var b = random.seeded(5)
    var c = random.seeded(6)
    const xs = a.shuffle([1, 2, 3, 4, 5, 6, 7, 8, 9, 10])
    expect b.shuffle([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]) == xs
    expect c.shuffle([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]) != xs
    expect xs.sorted() == [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
    expect a == b
    const nothing: List[String] = []
    expect a.pick(nothing) == none
    expect a.shuffle(nothing) == nothing
    expect a == b
    // 测试里系统给的种子是固定的。
    expect random.system_seed() == random.system_seed()
}

/// 骰子。
strand Dice @1 {
    keep r: random.Random = random.seeded(1)

    /// 掷一次。
    tool roll() -> I64 {
        return r.int(lo: 1, hi: 6)
    }
}

test "放在线里" {
    const dice = weave Dice
    var r = random.seeded(1)
    for i in 0..20 {
        expect dice.roll() == r.int(lo: 1, hi: 6)
    }
}

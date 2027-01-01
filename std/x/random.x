// 标准库 std.random：随机数（spec/std.md 第 13 节）。
// 算法是 MRG32k3a（P. L'Ecuyer，1999），只用整数的加、乘、取余，同一个种子在哪台机器上都得到同一串数。

const m1: I64 = 4_294_967_087
const m2: I64 = 4_294_944_443
const most: I64 = 9_223_372_036_854_775_807

/// 随机数生成器。用 `seeded` 建，字段是它现在的状态，不要自己改。
pub record Random {
    a: I64
    b: I64
    c: I64
    d: I64
    e: I64
    f: I64
}

/// 用种子建一个生成器。同一个种子总是得到同一串数，相邻的种子得到的数没有关系。
pub fn seeded(seed: I64) -> Random {
    // 种子拆成 22 位、21 位、21 位三段，再来回搅乱。每一步都能倒着算回去，所以不同的种子不会变成同一个状态。
    var x = left(a: seed, b: 4_194_304)
    const rest = (seed - x) / 4_194_304
    var y = left(a: rest, b: 2_097_152)
    var z = ((rest - y) / 2_097_152) + 1_048_576
    var steps: List[I64] = []
    for i in 0..24 {
        const p = (y + 1_403_580) % m1
        const q = (z + (810_728 * (i + 1))) % 2_147_483_647
        const next = (x + ((p * q) % m1)) % m1
        set x = y
        set y = z
        set z = next
        steps.push(next)
    }
    return Random {
        a: positive(steps[21]),
        b: steps[22],
        c: steps[23],
        d: positive(steps[12] % m2),
        e: steps[13] % m2,
        f: steps[14] % m2,
    }
}

/// 从系统取一个种子，每次都不一样。测试里总是同一个数。
pub native fn system_seed() -> I64

/// 从 `lo` 到 `hi` 的整数，两头都算，每个数的机会一样。`lo` 大于 `hi` 时断线。
pub fn (var r: Random) int(lo: I64, hi: I64) -> I64 {
    if lo > hi {
        fail("int of random: lo (\{lo}) is larger than hi (\{hi})")
    }
    // 一共有几个数，I64 装不下：直接在全部 I64 里抽，抽到范围外就重来。
    if lo <= 0 and hi >= most + lo {
        while true {
            var n = r.wide()
            if r.step() % 2 == 0 {
                set n = -1 - n
            }
            if n >= lo and n <= hi {
                return n
            }
        }
    }
    const count = hi - lo + 1
    // 末尾凑不满一轮的数不要，不然前面的数机会多一点。
    if count <= m1 {
        const end = m1 - (m1 % count)
        var n = r.step()
        while n >= end {
            set n = r.step()
        }
        return lo + (n % count)
    }
    const end = most - (most % count)
    var n = r.wide()
    while n >= end {
        set n = r.wide()
    }
    return lo + (n % count)
}

/// 0 到 1 之间的小数，可以是 0，不会是 1。
pub fn (var r: Random) float() -> F64 {
    // 53 位，正好是 F64 能精确表示的整数。
    return narrow[F64](r.wide() / 1024).unwrap_or(0.0) / 9_007_199_254_740_992.0
}

/// 随机取一项。空列表时是 `none`。
pub fn (var r: Random) pick[T](xs: List[T]) -> Option[T] {
    if xs.is_empty() {
        return none
    }
    return some(xs[r.int(lo: 0, hi: xs.len() - 1)])
}

/// 打乱以后的新列表，每种顺序的机会一样。
pub fn (var r: Random) shuffle[T](xs: List[T]) -> List[T] {
    var out = xs
    var i = out.len() - 1
    while i > 0 {
        const j = r.int(lo: 0, hi: i)
        const held = out[i]
        set out[i] = out[j]
        set out[j] = held
        set i = i - 1
    }
    return out
}

/// 走一步，得到 0 到 `m1`（不含）之间的整数。
fn (var r: Random) step() -> I64 {
    const p = left(a: (1_403_580 * r.b) - (810_728 * r.a), b: m1)
    const q = left(a: (527_612 * r.f) - (1_370_589 * r.d), b: m2)
    set r = Random { a: r.b, b: r.c, c: p, d: r.e, e: r.f, f: q }
    return left(a: p - q, b: m1)
}

/// 63 位的整数，每个数的机会一样。
fn (var r: Random) wide() -> I64 {
    var n = 0
    for i in 0..3 {
        set n = (n * 2_097_152) + r.int(lo: 0, hi: 2_097_151)
    }
    return n
}

/// 三个数全是 0 的状态走不动，第一个数不能是 0。
fn positive(n: I64) -> I64 {
    if n == 0 {
        return 1
    }
    return n
}

/// 除以正数 `b` 的余数，不会是负的。
fn left(a: I64, b: I64) -> I64 {
    const n = a % b
    if n < 0 {
        return n + b
    }
    return n
}

// 标准库 std.bigint：多大都放得下的整数（spec/std.md 第 35 节）。

use std.text

/// 一段存 9 位十进制数字。两段相乘再加上进位，I64 放得下。
const unit: I64 = 1000000000

/// 一个多大都行的整数。用 `bigint.of`、`bigint.parse` 得到，不要自己写字面量：里面的写法有规定，`==` 靠它判断相等。
pub record BigInt {
    /// 是不是负数。0 不是。
    negative: Bool
    /// 绝对值，每 9 位十进制数字一段，低位在前，最高的一段不是 0。0 是空的。
    parts: List[I64]
}

/// 由普通的整数得到。
pub fn of(n: I64) -> BigInt {
    var parts: List[I64] = []
    var rest = n
    while rest != 0 {
        // 负数一直按负数算：最小的 I64 没有对应的正数。
        const part = rest % unit
        if part < 0 {
            parts.push(-part)
        } else {
            parts.push(part)
        }
        set rest = rest / unit
    }
    return BigInt { negative: n < 0, parts: parts }
}

/// 读十进制的写法：开头可以有一个 `+` 或 `-`，不能有空白和 `_`。
pub fn parse(s: String) -> Result[BigInt, text.NumErr] {
    if s.is_empty() {
        return err(text.NumErr.empty)
    }
    const b = s.bytes()
    var first = 0
    if b[0] == 43 or b[0] == 45 {
        set first = 1
    }
    if first == b.len() {
        return err(text.NumErr.invalid)
    }
    for i in first..b.len() {
        if b[i] < 48 or b[i] > 57 {
            return err(text.NumErr.invalid)
        }
    }
    var parts: List[I64] = []
    var end = b.len()
    while end > first {
        var start = end - 9
        if start < first {
            set start = first
        }
        var part = 0
        for i in start..end {
            const digit: I64 = widen(b[i])
            set part = (part * 10) + (digit - 48)
        }
        parts.push(part)
        set end = start
    }
    return ok(make(negative: b[0] == 45, parts: parts))
}

/// 去掉高位多余的 0；0 没有负号。
fn make(negative: Bool, parts: List[I64]) -> BigInt {
    var out = parts
    while out.last() == some(0) {
        out.pop()
    }
    return BigInt { negative: negative and not out.is_empty(), parts: out }
}

/// 只比绝对值：小于、等于、大于时是 -1、0、1。
fn compare_parts(a: List[I64], b: List[I64]) -> I64 {
    if a.len() != b.len() {
        if a.len() < b.len() {
            return -1
        }
        return 1
    }
    var i = a.len() - 1
    while i >= 0 {
        if a[i] < b[i] {
            return -1
        }
        if a[i] > b[i] {
            return 1
        }
        set i = i - 1
    }
    return 0
}

/// 绝对值相加。
fn add_parts(a: List[I64], b: List[I64]) -> List[I64] {
    var out: List[I64] = []
    var carry = 0
    var i = 0
    while i < a.len() or i < b.len() or carry > 0 {
        var sum = carry
        if i < a.len() {
            set sum = sum + a[i]
        }
        if i < b.len() {
            set sum = sum + b[i]
        }
        if sum >= unit {
            out.push(sum - unit)
            set carry = 1
        } else {
            out.push(sum)
            set carry = 0
        }
        set i = i + 1
    }
    return out
}

/// 绝对值相减，`a` 不小于 `b`。
fn sub_parts(a: List[I64], b: List[I64]) -> List[I64] {
    var out: List[I64] = []
    var borrow = 0
    for i in 0..a.len() {
        var rest = a[i] - borrow
        if i < b.len() {
            set rest = rest - b[i]
        }
        if rest < 0 {
            out.push(rest + unit)
            set borrow = 1
        } else {
            out.push(rest)
            set borrow = 0
        }
    }
    return out
}

/// 绝对值乘以一段。
fn scale_parts(a: List[I64], by: I64) -> List[I64] {
    var out: List[I64] = []
    var carry = 0
    for x in a {
        const part = (x * by) + carry
        out.push(part % unit)
        set carry = part / unit
    }
    if carry > 0 {
        out.push(carry)
    }
    return out
}

/// 绝对值除以一段，得到商；余数放在最后一项。
fn split_short(a: List[I64], by: I64) -> List[I64] {
    var out = a
    var rest = 0
    var i = a.len() - 1
    while i >= 0 {
        const part = (rest * unit) + a[i]
        set out[i] = part / by
        set rest = part % by
        set i = i - 1
    }
    out.push(rest)
    return out
}

/// 商和余数。
pub record Division {
    /// 商，往 0 取整。
    quotient: BigInt
    /// 余数，正负和被除数一样。
    remainder: BigInt
}

/// 加。
pub fn (a: BigInt) add(other: BigInt) -> BigInt {
    if a.negative == other.negative {
        return make(negative: a.negative, parts: add_parts(a: a.parts, b: other.parts))
    }
    if compare_parts(a: a.parts, b: other.parts) < 0 {
        return make(negative: other.negative, parts: sub_parts(a: other.parts, b: a.parts))
    }
    return make(negative: a.negative, parts: sub_parts(a: a.parts, b: other.parts))
}

/// 减。
pub fn (a: BigInt) sub(other: BigInt) -> BigInt {
    return a.add(other.neg())
}

/// 乘。时间和两个数的位数之积成正比。
pub fn (a: BigInt) mul(other: BigInt) -> BigInt {
    const x = a.parts
    const y = other.parts
    var out: List[I64] = []
    for i in 0..x.len() + y.len() {
        out.push(0)
    }
    for i in 0..x.len() {
        var carry = 0
        for j in 0..y.len() {
            const part = (x[i] * y[j]) + (out[i + j] + carry)
            set out[i + j] = part % unit
            set carry = part / unit
        }
        set out[i + y.len()] = carry
    }
    return make(negative: a.negative != other.negative, parts: out)
}

/// 商，往 0 取整，和 `/` 一样。除以 0 时断线。
pub fn (a: BigInt) div(other: BigInt) -> BigInt {
    return a.div_rem(other).quotient
}

/// 余数，正负和被除数一样，和 `%` 一样。除以 0 时断线。
pub fn (a: BigInt) rem(other: BigInt) -> BigInt {
    return a.div_rem(other).remainder
}

/// 一次得到商和余数。除以 0 时断线。
pub fn (a: BigInt) div_rem(other: BigInt) -> Division {
    const n = other.parts.len()
    if n == 0 {
        fail("BigInt: division by zero")
    }
    const sign = a.negative != other.negative
    if compare_parts(a: a.parts, b: other.parts) < 0 {
        return Division { quotient: of(0), remainder: a }
    }
    if n == 1 {
        var q = split_short(a: a.parts, by: other.parts[0])
        const r = q.pop().unwrap_or(0)
        return Division {
            quotient: make(negative: sign, parts: q),
            remainder: make(negative: a.negative, parts: [r]),
        }
    }
    // 长除法（Knuth 算法 D）：先把两边放大，让除数的最高一段不小于 unit 的一半，每一段商最多估大 2。
    const factor = unit / (other.parts[n - 1] + 1)
    const v = scale_parts(a: other.parts, by: factor)
    var u = scale_parts(a: a.parts, by: factor)
    while u.len() <= a.parts.len() {
        u.push(0)
    }
    var q: List[I64] = []
    var j = a.parts.len() - n
    while j >= 0 {
        const top = (u[j + n] * unit) + u[j + n - 1]
        var guess = top / v[n - 1]
        var rest = top % v[n - 1]
        while guess >= unit or (rest < unit and guess * v[n - 2] > (rest * unit) + u[j + n - 2]) {
            set guess = guess - 1
            set rest = rest + v[n - 1]
            if rest >= unit {
                break
            }
        }
        // 从 `u` 里减去 `guess` 倍的 `v`。
        var carry = 0
        var borrow = 0
        for i in 0..n {
            const part = (guess * v[i]) + carry
            set carry = part / unit
            var left = u[i + j] - (part % unit) - borrow
            set borrow = 0
            if left < 0 {
                set left = left + unit
                set borrow = 1
            }
            set u[i + j] = left
        }
        const last = u[j + n] - carry - borrow
        set u[j + n] = last
        if last < 0 {
            // 估大了 1，加回来一个 `v`。
            set guess = guess - 1
            var back = 0
            for i in 0..n {
                const part = u[i + j] + v[i] + back
                set back = part / unit
                set u[i + j] = part % unit
            }
            set u[j + n] = last + back
        }
        q.push(guess)
        set j = j - 1
    }
    var r = split_short(a: u.take(n), by: factor)
    r.pop()
    return Division {
        quotient: make(negative: sign, parts: q.reversed()),
        remainder: make(negative: a.negative, parts: r),
    }
}

/// 相反数。
pub fn (a: BigInt) neg() -> BigInt {
    return make(negative: not a.negative, parts: a.parts)
}

/// 绝对值。
pub fn (a: BigInt) abs() -> BigInt {
    return make(negative: false, parts: a.parts)
}

/// 乘方。`power` 是负数时断线；0 的 0 次方是 1。
pub fn (a: BigInt) pow(power: I64) -> BigInt {
    if power < 0 {
        fail("BigInt.pow: power must not be negative")
    }
    var out = of(1)
    var base = a
    var left = power
    while left > 0 {
        if left % 2 == 1 {
            set out = out.mul(base)
        }
        set left = left / 2
        if left > 0 {
            set base = base.mul(base)
        }
    }
    return out
}

/// `a` 的 `power` 次方除以 `modulus` 的余数，中间的数不会变得很大。`power` 是负数、`modulus` 不是正数时断线。结果不是负数。
pub fn (a: BigInt) pow_mod(power: BigInt, modulus: BigInt) -> BigInt {
    if power.negative or modulus.negative or modulus.is_zero() {
        fail("BigInt.pow_mod: power must not be negative and modulus must be positive")
    }
    var out = of(1).rem(modulus)
    var base = a.rem(modulus)
    if base.negative {
        set base = base.add(modulus)
    }
    var left = power.parts
    while not left.is_empty() {
        // 每次取最低的一位二进制。
        var half = split_short(a: left, by: 2)
        if half.pop() == some(1) {
            set out = out.mul(base).rem(modulus)
        }
        set left = make(negative: false, parts: half).parts
        if not left.is_empty() {
            set base = base.mul(base).rem(modulus)
        }
    }
    return out
}

/// 最大公约数，不是负数。两个都是 0 时是 0。
pub fn (a: BigInt) gcd(other: BigInt) -> BigInt {
    var x = a.abs()
    var y = other.abs()
    while not y.is_zero() {
        const r = x.rem(y)
        set x = y
        set y = r
    }
    return x
}

/// 小于、等于、大于 `other` 时是 -1、0、1。相等也可以用 `==` 判断。
pub fn (a: BigInt) compare(other: BigInt) -> I64 {
    if a.negative != other.negative {
        if a.negative {
            return -1
        }
        return 1
    }
    const c = compare_parts(a: a.parts, b: other.parts)
    if a.negative {
        return -c
    }
    return c
}

/// 是不是 0。
pub fn (a: BigInt) is_zero() -> Bool {
    return a.parts.is_empty()
}

/// 换成普通的整数；放不下时是 `none`。
pub fn (a: BigInt) to_i64() -> Option[I64] {
    var n: I64 = 0
    var i = a.parts.len() - 1
    while i >= 0 {
        // 按负数累加，最小的 I64 才放得下。
        set n = n.checked_mul(unit)?.checked_sub(a.parts[i])?
        set i = i - 1
    }
    if a.negative {
        return some(n)
    }
    const zero: I64 = 0
    return zero.checked_sub(n)
}

/// 十进制的写法。
pub fn (a: BigInt) text() -> String {
    if a.is_zero() {
        return "0"
    }
    var out: List[String] = []
    if a.negative {
        out.push("-")
    }
    var i = a.parts.len() - 1
    out.push("\{a.parts[i]}")
    while i > 0 {
        set i = i - 1
        out.push(text.pad_left(s: "\{a.parts[i]}", width: 9, fill: '0'))
    }
    return text.join(parts: out, sep: "")
}

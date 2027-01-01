// 标准库 std.decimal：没有二进制误差的小数，算钱用（spec/std.md 第 36 节）。

use std.bigint
use std.text

/// 十进制小数，位数不限。用 `decimal.parse`、`decimal.of` 得到，不要自己写字面量：里面的写法有规定，`==` 靠它判断相等。
/// 末尾的 0 不保留：1.50 和 1.5 是同一个值。要固定的位数，写出来时用 `fixed`。
pub record Decimal {
    /// 去掉小数点以后的整数。
    units: bigint.BigInt
    /// 小数点后有几位，不是负数。
    digits: I64
}

/// 写法里的指数最大到这么多：再大的数会占很多内存。
const max_power: I64 = 10000

/// 由整数得到。
pub fn of(n: I64) -> Decimal {
    return Decimal { units: bigint.of(n), digits: 0 }
}

/// 由大整数得到，小数点往左移 `digits` 位：`decimal.make(units: bigint.of(1250), digits: 2)` 是 12.5。`digits` 是负数时往右移。
pub fn make(units: bigint.BigInt, digits: I64) -> Decimal {
    if units.is_zero() {
        return of(0)
    }
    if digits <= 0 {
        return Decimal { units: units.mul(ten(-digits)), digits: 0 }
    }
    // 去掉末尾的 0。
    const shown = units.text().bytes()
    var zeros = 0
    while zeros < digits and shown[shown.len() - 1 - zeros] == 48 {
        set zeros = zeros + 1
    }
    if zeros == 0 {
        return Decimal { units: units, digits: digits }
    }
    return Decimal { units: units.div(ten(zeros)), digits: digits - zeros }
}

/// 10 的 `n` 次方。
fn ten(n: I64) -> bigint.BigInt {
    return bigint.of(10).pow(n)
}

/// 读 `12.50`、`-0.5`、`+3`、`1.5e-7` 这样的写法：小数点两边都要有数字，不能有空白和逗号。
/// 指数超出正负 10000 时是 `out_of_range`。
pub fn parse(s: String) -> Result[Decimal, text.NumErr] {
    if s.is_empty() {
        return err(text.NumErr.empty)
    }
    var body = s
    var power = 0
    for sep in ["e", "E"] {
        match text.split_once(s: s, sep: sep) {
            some(p) => {
                set body = p.left
                set power = text.parse_int(p.right).map_err(|e| no_empty(e))?
            }
            none => {}
        }
    }
    if power > max_power or power < -max_power {
        return err(text.NumErr.out_of_range)
    }
    const point = text.split_once(s: body, sep: ".") else {
        const whole = bigint.parse(body).map_err(|e| no_empty(e))?
        return ok(make(units: whole, digits: -power))
    }
    const left = point.left
    const right = point.right
    const last = left.bytes().len() - 1
    if right.is_empty() or last < 0 or left.bytes()[last] < 48 or right.bytes()[0] < 48 {
        return err(text.NumErr.invalid)
    }
    const all = bigint.parse("\{left}\{right}").map_err(|e| no_empty(e))?
    return ok(make(units: all, digits: right.len() - power))
}

/// 中间少了一段，是写法不对，不是空的。
fn no_empty(e: text.NumErr) -> text.NumErr {
    if e == text.NumErr.empty {
        return text.NumErr.invalid
    }
    return e
}

/// 由 F64 得到：按它写出来的样子，`0.1` 就是 0.1。`nan`、`inf` 是 `none`。
pub fn of_float(x: F64) -> Option[Decimal] {
    return parse("\{x}").ok()
}

/// 小数点后都补到 `digits` 位时的整数。
fn (a: Decimal) scaled(digits: I64) -> bigint.BigInt {
    return a.units.mul(ten(digits - a.digits))
}

/// 两个数里较多的小数位数。
fn common(a: Decimal, b: Decimal) -> I64 {
    if a.digits > b.digits {
        return a.digits
    }
    return b.digits
}

/// 加，没有误差。
pub fn (a: Decimal) add(other: Decimal) -> Decimal {
    const d = common(a: a, b: other)
    return make(units: a.scaled(d).add(other.scaled(d)), digits: d)
}

/// 减，没有误差。
pub fn (a: Decimal) sub(other: Decimal) -> Decimal {
    return a.add(other.neg())
}

/// 乘，没有误差。
pub fn (a: Decimal) mul(other: Decimal) -> Decimal {
    return make(units: a.units.mul(other.units), digits: a.digits + other.digits)
}

/// 除，结果四舍五入到小数点后 `digits` 位（负数是十位、百位……）。除以 0 时断线。
pub fn (a: Decimal) div(other: Decimal, digits: I64) -> Decimal {
    if other.is_zero() {
        fail("Decimal: division by zero")
    }
    // a / b 等于两个整数相除再移小数点；先移好，商的个位就是要留的最后一位。
    const shift = digits + other.digits - a.digits
    var top = a.units
    var bottom = other.units
    if shift >= 0 {
        set top = top.mul(ten(shift))
    } else {
        set bottom = bottom.mul(ten(-shift))
    }
    return make(units: near(top: top, bottom: bottom, even: false), digits: digits)
}

/// 整数相除，取最近的整数。正好一半时远离 0；`even` 为真时取偶数。
fn near(top: bigint.BigInt, bottom: bigint.BigInt, even: Bool) -> bigint.BigInt {
    const d = top.div_rem(bottom)
    const twice = d.remainder.abs().mul(bigint.of(2)).compare(bottom.abs())
    const odd = not d.quotient.rem(bigint.of(2)).is_zero()
    if twice < 0 or (twice == 0 and even and not odd) {
        return d.quotient
    }
    if top.negative != bottom.negative {
        return d.quotient.sub(bigint.of(1))
    }
    return d.quotient.add(bigint.of(1))
}

/// 四舍五入到小数点后 `digits` 位，正好一半时远离 0；负数是十位、百位……。
pub fn (a: Decimal) round(digits: I64) -> Decimal {
    if digits >= a.digits {
        return a
    }
    return make(
        units: near(top: a.units, bottom: ten(a.digits - digits), even: false),
        digits: digits,
    )
}

/// 同 `round`，正好一半时取偶数（银行家舍入）：2.5 是 2，3.5 是 4。
pub fn (a: Decimal) round_even(digits: I64) -> Decimal {
    if digits >= a.digits {
        return a
    }
    return make(
        units: near(top: a.units, bottom: ten(a.digits - digits), even: true),
        digits: digits,
    )
}

/// 去掉小数点后第 `digits` 位以后的部分。
pub fn (a: Decimal) trunc(digits: I64) -> Decimal {
    if digits >= a.digits {
        return a
    }
    return make(units: a.units.div(ten(a.digits - digits)), digits: digits)
}

/// 相反数。
pub fn (a: Decimal) neg() -> Decimal {
    return Decimal { units: a.units.neg(), digits: a.digits }
}

/// 绝对值。
pub fn (a: Decimal) abs() -> Decimal {
    return Decimal { units: a.units.abs(), digits: a.digits }
}

/// 小于、等于、大于 `other` 时是 -1、0、1。相等也可以用 `==` 判断。
pub fn (a: Decimal) compare(other: Decimal) -> I64 {
    const d = common(a: a, b: other)
    return a.scaled(d).compare(other.scaled(d))
}

/// 是不是 0。
pub fn (a: Decimal) is_zero() -> Bool {
    return a.units.is_zero()
}

/// 是不是负数。
pub fn (a: Decimal) is_negative() -> Bool {
    return a.units.negative
}

/// 换成整数；有小数部分、放不下时是 `none`。
pub fn (a: Decimal) to_i64() -> Option[I64] {
    if a.digits > 0 {
        return none
    }
    return a.units.to_i64()
}

/// 换成最接近的 F64。
pub fn (a: Decimal) to_float() -> F64 {
    return text.parse_float(a.text()).unwrap_or(0.0)
}

/// 写出来，末尾不带多余的 0：`12.5`、`-3`。
pub fn (a: Decimal) text() -> String {
    return a.fixed(a.digits)
}

/// 写出来，小数点后正好 `digits` 位，多出来的四舍五入，不够的补 0：12.5 取两位是 `12.50`。`digits` 是负数时当作 0。
pub fn (a: Decimal) fixed(digits: I64) -> String {
    var d = digits
    if d < 0 {
        set d = 0
    }
    const r = a.round(d)
    const all = text.pad_left(s: r.abs().scaled(d).text(), width: d + 1, fill: '0').bytes()
    const point = all.len() - d
    var sign = ""
    if r.is_negative() {
        set sign = "-"
    }
    const whole = text.decode_lossy(all.slice(start: 0, end: point))
    if d == 0 {
        return "\{sign}\{whole}"
    }
    return "\{sign}\{whole}.\{text.decode_lossy(all.slice(start: point, end: all.len()))}"
}

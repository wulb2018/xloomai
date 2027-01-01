// 标准库 std.math：数学函数（spec/std.md 第 3 节）。

use std.text as txt

/// 圆周率 π。
pub const pi: F64 = 3.141592653589793

/// 自然对数的底 e。
pub const e: F64 = 2.718281828459045

/// 最小的 `I8`。
pub const min_i8: I8 = -128

/// 最大的 `I8`。
pub const max_i8: I8 = 127

/// 最大的 `U8`。
pub const max_u8: U8 = 255

/// 最小的 `I16`。
pub const min_i16: I16 = -32768

/// 最大的 `I16`。
pub const max_i16: I16 = 32767

/// 最大的 `U16`。
pub const max_u16: U16 = 65535

/// 最小的 `I32`。
pub const min_i32: I32 = -2147483648

/// 最大的 `I32`。
pub const max_i32: I32 = 2147483647

/// 最大的 `U32`。
pub const max_u32: U32 = 4294967295

/// 最小的 `I64`。
pub const min_i64: I64 = -9223372036854775808

/// 最大的 `I64`。
pub const max_i64: I64 = 9223372036854775807

/// 最大的 `U64`。
pub const max_u64: U64 = 18446744073709551615

/// 平方根。负数的平方根是 NaN。
pub native fn sqrt(x: F64) -> F64

/// `base` 的 `power` 次方。
pub native fn pow(base: F64, power: F64) -> F64

/// e 的 `x` 次方。
pub native fn exp(x: F64) -> F64

/// 自然对数。`x` 为 0 时是负无穷，小于 0 时是 NaN。
pub native fn ln(x: F64) -> F64

/// 以 10 为底的对数。
pub native fn log10(x: F64) -> F64

/// 正弦，`x` 是弧度。
pub native fn sin(x: F64) -> F64

/// 余弦，`x` 是弧度。
pub native fn cos(x: F64) -> F64

/// 正切，`x` 是弧度。
pub native fn tan(x: F64) -> F64

/// 点 (`x`, `y`) 的方位角（弧度，-π 到 π）。
pub native fn atan2(y: F64, x: F64) -> F64

/// 绝对值。`-0.0` 的绝对值是 `0.0`。
pub native fn abs(x: F64) -> F64

/// 两个值中较小的一个；相等时是 `a`。
pub fn min[T: Order](a: T, b: T) -> T {
    if b < a {
        return b
    }
    return a
}

/// 两个值中较大的一个；相等时是 `a`。
pub fn max[T: Order](a: T, b: T) -> T {
    if b > a {
        return b
    }
    return a
}

/// 把 `x` 限制在 `lo` 到 `hi` 之间（含两端）。`lo` 大于 `hi` 是程序的 bug，这根线断线。
pub fn clamp[T: Order](x: T, lo: T, hi: T) -> T {
    if hi < lo {
        fail("math.clamp: lo is larger than hi")
    }
    if x < lo {
        return lo
    }
    if x > hi {
        return hi
    }
    return x
}

/// 四舍五入到小数点后 `digits` 位，结果还是小数。`digits` 是 0 时取整，是负数时取整到十位、百位……
/// 和 `text.fixed` 的规则一样：`1.005` 取两位是 `1.01`。要整数，用预置的 `round`。
pub fn round_to(x: F64, digits: I64) -> F64 {
    return txt.parse_float(txt.fixed(x: x, digits: digits)).unwrap_or(x)
}

/// 往小取到小数点后 `digits` 位：`-1.21` 取一位是 `-1.3`。
pub fn floor_to(x: F64, digits: I64) -> F64 {
    const near = round_to(x: x, digits: digits)
    if near > x {
        return round_to(x: near - unit(digits), digits: digits)
    }
    return near
}

/// 往大取到小数点后 `digits` 位：`1.21` 取一位是 `1.3`。
pub fn ceil_to(x: F64, digits: I64) -> F64 {
    const near = round_to(x: x, digits: digits)
    if near < x {
        return round_to(x: near + unit(digits), digits: digits)
    }
    return near
}

/// 去掉小数点后第 `digits` 位以后的部分：`1.29` 取一位是 `1.2`，`-1.29` 是 `-1.2`。
pub fn trunc_to(x: F64, digits: I64) -> F64 {
    if x < 0.0 {
        return ceil_to(x: x, digits: digits)
    }
    return floor_to(x: x, digits: digits)
}

/// 小数点后第 `digits` 位上的 1。
fn unit(digits: I64) -> F64 {
    return txt.parse_float("1e\{-digits}").unwrap_or(0.0)
}

/// 是不是 `nan`（不是数：例如 0.0 除以 0.0 的结果）。`nan` 和自己也不相等。
pub fn is_nan(x: F64) -> Bool {
    return x != x
}

/// 是不是正无穷或负无穷。
pub fn is_infinite(x: F64) -> Bool {
    return not is_nan(x) and is_nan(x - x)
}

/// 小数在内存里的 64 位（IEEE 754）。
pub native fn to_bits(x: F64) -> U64

/// 把 64 位当作小数（IEEE 754），和 `to_bits` 相反。
pub native fn from_bits(bits: U64) -> F64

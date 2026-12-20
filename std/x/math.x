// 标准库 std.math：数学函数（spec/std.md 第 3 节）。

/// 圆周率 π。
pub const pi: F64 = 3.141592653589793

/// 自然对数的底 e。
pub const e: F64 = 2.718281828459045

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
        fail("math.clamp：lo 大于 hi")
    }
    if x < lo {
        return lo
    }
    if x > hi {
        return hi
    }
    return x
}

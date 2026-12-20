use std.math
use std.text
use std.time

// 在 xhost 里通过 JSON 使用标准库，见 runtime/README.md。

/// 一个实数的常用变换。
record Values {
    magnitude: F64
    root: F64
    exponential: F64
    natural_log: F64
    decimal_log: F64
}

/// 极坐标、三角函数和测量时间。
record Polar {
    radius: F64
    angle: F64
    sine: F64
    cosine: F64
    tangent: F64
    unix_ms: I64
    elapsed_ns: I64
}

// 先按较大分量缩放，避免平方时过早上溢或下溢。
fn radius(x: F64, y: F64) -> F64 {
    const scale = math.max(a: math.abs(x), b: math.abs(y))
    if scale == 0.0 {
        return 0.0
    }
    const a = x / scale
    const b = y / scale
    return scale * math.sqrt((a * a) + (b * b))
}

/// 可供模型调用的科学计算器。
strand Calculator @1 {
    weave {
        log("科学计算器已就绪")
    }

    /// 解析文本中的小数或科学记数法，保留解析错误。
    /// s: 一个完整的数字
    tool parse(s: String) -> Result[F64, text.NumErr] {
        return text.parse_float(s)
    }

    /// 求绝对值、平方根、指数和对数，保留超出定义域的特殊值。
    /// x: 输入实数
    tool values(x: F64) -> Values {
        return Values {
            magnitude: math.abs(x),
            root: math.sqrt(x),
            exponential: math.exp(x),
            natural_log: math.ln(x),
            decimal_log: math.log10(x)
        }
    }

    /// 计算乘方。
    /// base: 底数
    /// exponent: 指数
    tool power(base: F64, exponent: F64) -> F64 {
        return math.pow(base: base, power: exponent)
    }

    /// 直角坐标转换为极坐标，角度使用弧度。
    /// x: 横坐标
    /// y: 纵坐标
    tool polar(x: F64, y: F64) -> Polar {
        const start = time.monotonic()
        const angle = math.atan2(y: y, x: x)
        return Polar {
            radius: radius(x: x, y: y),
            angle: angle,
            sine: math.sin(angle),
            cosine: math.cos(angle),
            tangent: math.tan(angle),
            unix_ms: time.unix_ms(time.now()),
            elapsed_ns: time.to_ns(time.monotonic() - start)
        }
    }
}

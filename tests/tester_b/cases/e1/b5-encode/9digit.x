// case: 模块名以数字开头时，类型、接口和线名按 3.4 转写
// stage: lower
// expect: ok
record Point {
    x: I64
}

/// 读数。
interface Meter @1 {
    /// 当前值。
    fn value() -> I64
}

/// 盒子。
strand Box @1 {
    /// 读数服务。
    give meter: Meter@1

    weave {
        provide meter = self
    }

    fn value() -> I64 {
        return 9
    }

    /// 读出这个点。
    tool read() -> Point {
        return Point { x: 1 }
    }

    /// 返回固定整数。
    tool n() -> I64 {
        return 9
    }
}

/// 读取。
strand Reader @1 {
    need meter: Meter@1

    weave {
    }

    /// 读提供方。
    tool peek() -> I64 {
        return meter.value()
    }
}

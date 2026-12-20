// case: 消费方 need 的接口名随提供方模块名一起转写
// stage: lower
// expect: ok
/// 读数。
interface Meter @1 {
    /// 当前值。
    fn value() -> I64
}

/// 读取。
strand Reader @1 {
    need meter: Meter@1

    weave {
    }

    /// 读提供方。
    tool n() -> I64 {
        return meter.value()
    }
}

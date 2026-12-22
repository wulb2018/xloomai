// case: ro3-keys-x0444
// stage: types
// expect: error X0444 @ 28
// expect: error X0444 @ 31

use std.upgrade

/// 接口。
pub interface W @1 {
    /// 运行。
    fn f() -> I64
}

/// 膜。
membrane Mem @1 {
    from shared "demo"
    field v: I64 at 0 read
}

/// 主控。
strand M @1 {
    need req_w: W@1
    need opt_m: Mem@1 optional

    /// 必需依赖与膜（即使可选）报 X0444。
    tool bad_keys() -> Result[Unit, upgrade.Refused] uses reweave {
        reweave {
            replace req_w with "a.xs"
        }?
        reweave {
            replace opt_m with "b.xs"
        }?
        return ok(())
    }
}

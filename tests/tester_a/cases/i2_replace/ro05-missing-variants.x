// case: ro5-missing-refused-variants
// stage: types
// expect: error X0310 @ 22

use std.upgrade

/// 接口。
pub interface W @1 {
    /// 运行。
    fn f() -> I64
}

/// 主控。
strand M @1 {
    need w: W@1 optional

    /// 漏掉 failed 与 rejected 报 X0310。
    tool incomplete() -> I64 uses reweave {
        const r: Result[Unit, upgrade.Refused] = reweave {
            replace w with "a.xs"
        }
        return match r {
            ok(_) => 0
            err(denied) => 1
            err(missing) => 2
            err(busy) => 3
            err(bad_image(_)) => 4
            err(conflict(_)) => 5
        }
    }
}

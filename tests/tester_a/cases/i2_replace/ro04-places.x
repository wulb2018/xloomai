// case: ro4-forbidden-places-and-missing-effect
// stage: types
// expect: error X0441 @ 22
// expect: error X0442 @ 30
// expect: error X0442 @ 37
// expect: error X0442 @ 52

use std.upgrade

/// 接口。
pub interface W @1 {
    /// 运行。
    fn f() -> I64
}

/// 主控。
strand M @1 {
    need w: W@1 optional

    /// 缺 uses reweave。
    tool no_effect() -> Result[Unit, upgrade.Refused] {
        return reweave {
            replace w with "a.xs"
        }
    }

    /// trial 与 hold 中禁止。
    tool in_trial_and_hold() -> Result[Unit, upgrade.Refused] uses reweave {
        trial {
            reweave {
                replace w with "a.xs"
            }?
        } otherwise {
            log("ok")
        }
        hold {
            reweave {
                replace w with "a.xs"
            }?
        }
        return ok(())
    }

    fn do_rep() -> Result[Unit, upgrade.Refused] uses reweave, pay {
        return reweave {
            replace w with "a.xs"
        }
    }

    /// pay 调用中禁止。
    tool in_pay() -> I64 uses reweave, pay {
        const r = pay do_rep() within 1s
        return match r {
            ok(_) => 1
            err(_) => 0
        }
    }
}

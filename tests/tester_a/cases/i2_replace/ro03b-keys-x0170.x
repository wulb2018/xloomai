// case: ro3b-keys-x0170
// stage: types
// expect: error X0170 @ 13
// expect: error X0170 @ 20

use std.upgrade

/// 主控。
strand M @1 {
    /// 不存在的依赖名报 X0170。
    tool bad_key() -> Result[Unit, upgrade.Refused] uses reweave {
        reweave {
            replace no_such with "c.xs"
        }?
        return ok(())
    }
}

fn top_level() -> Result[Unit, upgrade.Refused] uses reweave {
    reweave {
        replace w with "a.xs"
    }?
    return ok(())
}

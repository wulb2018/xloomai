// case: ro1-ro5-valid-forms-and-refused-match
// stage: types
// expect: ok

use std.upgrade

/// 工作接口。
pub interface Worker @1 {
    /// 运行。
    fn run(n: I64) -> I64
}

/// 存储接口。
pub interface Store @1 {
    /// 保存。
    fn put(n: I64)
}

/// 主控线：不写 use std.upgrade 也能用 reweave replace，含各种写法与八分支 match。
strand Main @1 {
    need worker: Worker@1 optional
    need store: Store@1 optional
    var last_ok: Bool = false

    /// 接 ?、多键、八种 Refused 分支、else、return。
    tool upgrade_all(p1: String, p2: String) -> Result[Unit, upgrade.Refused] uses reweave {
        reweave {
            replace worker with p1
        }?
        const r1 = reweave {
            replace worker with p1
            replace store with p2
        }
        set last_ok = match r1 {
            ok(_) => true
            err(failed(reason)) => reason.len() >= 0
            err(rejected) => false
            err(denied) => false
            err(missing) => false
            err(busy) => false
            err(bad_image(_)) => false
            err(conflict(_)) => false
        }
        const u = reweave {
            replace worker with p1
        } else |e| {
            return err(e)
        }
        return ok(u)
    }

    /// 写在 fn、循环、分支、otherwise 里。
    fn helper(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        for i in 0..2 {
            if i == 1 {
                const r = reweave {
                    replace worker with path
                }
                set last_ok = match r {
                    ok(_) => true
                    err(_) => false
                }
            }
        }
        trial {
            const x = 1
            if x == 0 {
                log("zero")
            }
        } otherwise {
            reweave {
                replace worker with path
            }?
        }
        return ok(())
    }

    /// 写在 apply 里。
    tool with_draft(path: String) -> Preview[I64] uses reweave {
        draft {
            return 1
        }
        apply(x) {
            const r = reweave {
                replace worker with path
            }
            match r {
                ok(_) => log("\{x}")
                err(_) => log("err")
            }
        }
    }
}

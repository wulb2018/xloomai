// 换掉自己（types.md 8.6）：agent 编出新版本以后，调用旧版本的工具换过去。
// 计数用 `keep` 交给新版本；换坏了宿主退回旧版本，原因用 `last_reason` 读。
use std.upgrade

/// 能换成新版本的计数器。
strand Counter @1 {
    keep n: I64 = 0

    weave {
        const reason = upgrade.last_failure() else {
            return
        }
        log("上次没换成：\{reason}")
    }

    /// 加一，返回加完以后的数。
    tool bump() -> I64 {
        set n = n + 1
        return n
    }

    /// 换成新版本。返回成功只表示已登记，这次调用结束以后才换。
    /// path: 新镜像，相对于宿主放行的目录
    tool upgrade_to(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        reweave {
            replace self with path
        }?
        log("已登记：\{path}")
        return ok(())
    }

    /// 上次为什么没换成。没有失败过时没有值。
    tool last_reason() -> Option[String] {
        return upgrade.last_failure()
    }
}

// std.upgrade：线换掉自己（spec/std.md 第 8 节，spec/types.md 8.6）。
// `reweave { replace self with 路径 }` 由编译器变成对 `replace_self` 的调用。

/// 换自己的请求没有登记成功的原因。旧版本照常运行，不受影响。
pub choice Refused {
    /// 宿主没有放行，或者路径不在放行的目录里。
    denied
    /// 文件不存在，或者读不出来。
    missing
    /// 不是可用的镜像，ABI 版本不支持，或者不是同一根线。
    bad_image(reason: String)
    /// 装配检查不通过，或者 `keep` 的结构变了又没有对应的 `migrate`。
    conflict(reason: String)
    /// 已经有一个请求在等。
    busy
}

/// 宿主的回答（xir.md 7.6）。
record Reply {
    status: I64
    reason: String
}

/// 这根线最近一次换自己失败的原因：请求登记成功了，到真正换的时候才失败，宿主已经退回旧版本。
/// 没有失败过时是 `none`。下一次请求登记成功以后清掉。
pub fn last_failure() -> Option[String] {
    const r = failure()
    if r.status == 0 {
        return none
    }
    return some(r.reason)
}

/// `reweave { replace self with path }` 就是调用它。
fn replace_self(path: String) -> Result[Unit, Refused] {
    const r = request(path)
    if r.status == 0 {
        return ok(())
    }
    if r.status == 2 {
        return err(Refused.missing)
    }
    if r.status == 3 {
        return err(Refused.bad_image(reason: r.reason))
    }
    if r.status == 4 {
        return err(Refused.conflict(reason: r.reason))
    }
    if r.status == 5 {
        return err(Refused.busy)
    }
    return err(Refused.denied)
}

/// 宿主的 `host.reweave`。
native fn request(path: String) -> Reply

/// 宿主的 `host.reweave_error`。
native fn failure() -> Reply

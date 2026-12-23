// std.upgrade：换线、装插件（spec/std.md 第 8 节，spec/types.md 8.6 到 8.8）。
// `reweave { replace self with 路径 }` 由编译器变成对 `replace_self` 的调用；
// `reweave { replace 键 with 路径 }`、`reweave { insert 路径 }`、`reweave { retire 全名 }` 由编译器写成宿主操作，
// 再用 `outcome` 把回答换成 `Result`。

/// 没有换成、没有装上、没有拆掉的原因。原来的线照常运行，不受影响。
/// 换自己时只会得到前五种，表示请求没有登记成功。
pub choice Refused {
    /// 宿主没有放行，或者路径不在放行的目录里。
    denied
    /// 文件不存在，或者读不出来。
    missing
    /// 不是可用的镜像，ABI 版本不支持，或者不是同一根线。
    bad_image(reason: String)
    /// 装配检查不通过，`keep` 的结构变了又没有对应的 `migrate`，或者现在换不了、装不上、拆不了那根线。
    conflict(reason: String)
    /// 已经有一个请求在等。
    busy
    /// 做了，但新的线没起来，已经退回原来的样子。换自己时没有。
    failed(reason: String)
    /// 新的线要的权限变多，没有得到同意。换自己时没有。
    rejected
}

/// 宿主的回答（xir.md 7.6 到 7.8）。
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

/// 这根线用 `reweave { insert 路径 }` 装上、现在还在的线的全名，先装的在前。
pub native fn inserted() -> List[String]

/// `reweave { replace self with path }` 就是调用它。
fn replace_self(path: String) -> Result[Unit, Refused] {
    return outcome(request(path))
}

/// 把宿主的回答换成 `reweave` 的结果。
fn outcome(r: Reply) -> Result[Unit, Refused] {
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
    if r.status == 6 {
        return err(Refused.failed(reason: r.reason))
    }
    if r.status == 7 {
        return err(Refused.rejected)
    }
    return err(Refused.denied)
}

/// 宿主的 `host.reweave`。
native fn request(path: String) -> Reply

/// 宿主的 `host.reweave_error`。
native fn failure() -> Reply

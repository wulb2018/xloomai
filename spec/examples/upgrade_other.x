// 换掉别的线（types.md 8.7）：主控的线把干活的线换成新版本，自己一直开着。
// 依赖写成可选的，换的时候 `during` 先退出，换完再进来。
use std.upgrade

/// 干活。
interface Worker @1 {
    fn run(n: I64) -> I64
}

/// 存结果。
interface Store @1 {
    fn put(n: I64)
}

/// 主控。
strand Main @1 {
    need worker: Worker@1 optional
    need store: Store@1 optional

    var last: I64 = 0

    during worker {
        const r = worker.run(1)
        set last = r
        log("算好了：\{r}")
    }

    /// 最近一次的结果。
    tool last_result() -> I64 {
        return last
    }

    /// 换上干活的线的新版本。返回成功时已经换好。
    /// path: 新镜像，相对于宿主放行的目录
    tool upgrade_worker(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        reweave {
            replace worker with path
        }?
        log("换好了：\{path}")
        return ok(())
    }

    /// 两根线一起换：要么都换成，要么都不换。返回结果的说明。
    /// dir: 放新镜像的目录，相对于宿主放行的目录
    tool upgrade_both(dir: String) -> String uses reweave {
        const r = reweave {
            replace worker with "\{dir}/worker.xs"
            replace store with "\{dir}/store.xs"
        }
        return match r {
            ok(_) => "两根都换好了"
            err(failed(reason)) => "新版本没起来，已经退回：\{reason}"
            err(rejected) => "新版本要的权限变多，没有得到同意"
            err(denied) => "宿主没有放行"
            err(missing) => "找不到新镜像"
            err(busy) => "上一次还没换完"
            err(bad_image(reason)) => "镜像不能用：\{reason}"
            err(conflict(reason)) => "现在换不了：\{reason}"
        }
    }
}

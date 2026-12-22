// 测试不联网，也不读 key：假的网络看到的是占位符（net.md 3.1）。
use std.net

/// 把收到的 key 头部写在回答里。
strand FakeHttp @1 {
    /// 假的网络。
    give http: net.Http@1

    weave {
        provide http = self
    }

    fn get(url: String) -> Result[net.Response, net.NetErr] {
        return err(net.NetErr.refused)
    }

    fn read(req: net.Request) -> Result[net.Response, net.NetErr] {
        return err(net.NetErr.refused)
    }

    fn send(req: net.Request) -> Result[net.Response, net.NetErr] uses fire {
        const key = req.header("x-api-key") else {
            return ok(net.Response.empty(401))
        }
        return ok(net.Response.of_text(key))
    }
}

test "请求里带着 key 的占位符" {
    weave FakeHttp
    const m = weave Model
    const r = fire m.ask("你好")
        compensate none
    expect r == ok("\u{1}model\u{1}")
}

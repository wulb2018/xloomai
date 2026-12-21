// case: N1 D1 http.send 缺 fire(X0411)/缺 uses fire(X0441) 与 lambda 调 http(X0442)
// stage: types
// expect: error X0480 @ 12
// expect: error X0411 @ 16
// expect: error X0441 @ 23
// expect: error X0442 @ 31

use std.net

/// 网络错误检查线。
strand NetErrs @1 {
    need http: net.Http@1

    /// 缺 fire 报 X0411。
    tool no_fire() uses fire {
        const r = http.send(req: net.Request.post(url: "https://a.com", body: "x", content_type: "text/plain"))
        log("\{r}")
    }

    /// 缺 uses fire 报 X0441。
    tool no_uses_fire() {
        const req = net.Request.post(url: "https://a.com", body: "x", content_type: "text/plain")
        const r = fire http.send(req: req)
            compensate none
        log("\{r}")
    }

    /// lambda 里调用 http.get 报 X0442。
    tool in_lambda() {
        const urls = ["https://a.com"]
        const rs = urls.map(|u| http.get(url: u))
        log("\{rs.len()}")
    }
}

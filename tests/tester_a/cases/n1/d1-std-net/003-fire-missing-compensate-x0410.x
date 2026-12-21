// case: N1 D1 fire 缺 compensate 报 X0410
// stage: syntax
// expect: error X0410 @ 13

use std.net

/// 缺 compensate 测试线。
strand NoComp @1 {
    need http: net.Http@1

    /// 缺 compensate 报 X0410。
    tool no_comp() uses fire {
        const r = fire http.send(req: net.Request.post(url: "https://a.com", body: "x", content_type: "text/plain"))
        log("\{r}")
    }
}

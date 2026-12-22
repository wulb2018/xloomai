use std.net

/// 查天气。
strand Weather @1 {
    need http: net.Http@1

    /// 查一个城市现在的天气。
    /// city: 城市名
    tool now(city: String) -> Result[String, net.NetErr] {
        const resp = http.get(url: "https://api.example.com/w?city=\{city}")?
        if not resp.is_ok() {
            return ok("查不到：\{resp.status}")
        }
        return ok(resp.text())
    }

    /// 订阅一个城市的天气提醒，返回状态码。
    /// city: 城市名
    tool subscribe(city: String) -> Result[U16, net.NetErr] uses fire {
        const r = fire http.send(
            req: net.Request.post(
                url: "https://api.example.com/subs",
                body: city,
                content_type: "text/plain",
            ),
        )?
            compensate none
        return ok(r.status)
    }
}

use std.net

/// 对外的 HTTP 接口：`listen ":8080" to Api.web`（见 x.pack）。
strand Api @1 {
    /// 网页服务。
    give web: net.Handler@1
    var hits: I64 = 0

    weave {
        provide web = self
    }

    fn handle(req: net.Request) -> net.Response {
        set hits = hits + 1
        if req.path() == "/hits" {
            return net.Response.of_text(body: "\{hits}")
        }
        return net.Response.empty(status: 404)
    }
}

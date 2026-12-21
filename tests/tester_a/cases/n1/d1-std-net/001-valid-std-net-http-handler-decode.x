// case: N1 D1 std.net.Http、Handler、Request/Response 方法与 text.decode/decode_lossy 合法检查
// stage: types
// expect: ok

use std.net
use std.text

/// 网络客户端与入站处理测试线。
strand NetDemo @1 {
    need http: net.Http@1
    /// 入站处理。
    give web: net.Handler@1

    weave {
        provide web = self
    }

    fn handle(req: net.Request) -> net.Response {
        const body = req.text()
        const hdr = req.header(name: "x-id")
        const p = req.path()
        log("\{body},\{hdr},\{p}")
        if p == "/json" {
            return net.Response.of_json(body: "{\"ok\":true}")
        }
        if p == "/empty" {
            return net.Response.empty(status: 204)
        }
        return net.Response.of_text(body: "hello")
    }

    /// 发起读与写请求，并测试 Bytes 解码。
    tool fetch(raw: Bytes) -> Result[String, net.NetErr] uses fire {
        const r1 = http.get(url: "https://example.com")?
        const ok1 = r1.is_ok()
        const st = r1.status
        const ct = r1.header(name: "content-type")
        const txt = r1.text()

        const req = net.Request.get(url: "https://example.com/a")
        const r2 = http.read(req: req) else {
            return ok("fallback")
        }

        const post_req = net.Request.post(url: "https://example.com/p", body: "hi", content_type: "text/plain")
        const r3 = fire http.send(req: post_req)?
            compensate none

        const strict: Option[String] = text.decode(b: raw)
        const loose: String = text.decode_lossy(b: raw)
        log("\{ok1},\{st},\{ct},\{txt},\{r2.status},\{r3.status},\{strict},\{loose}")
        return ok(loose)
    }
}

// 标准库 std.net：HTTP 的出站与入站（spec/net.md）。
//
// 这里只有接口和类型。`Http` 由宿主提供：线写 `need net: std.net.Http@1`，宿主在织入时把它接到
// 自己的 HTTP 客户端上，只放行这个包在 x.pack 里得到的地址（net.md 第 3 节）。测试时由测试文件里
// `give` 了 `Http` 的假线提供，不联网（testing.md 第 3 节）。

use std.text

/// 请求的方法。
pub choice Method {
    /// 读取。
    get
    /// 只读头部。
    head
    /// 提交。
    post
    /// 整体替换。
    put
    /// 部分修改。
    patch
    /// 删除。
    delete
}

/// 一个头部。名字按小写比较。
pub record Header {
    /// 名字，例如 `content-type`。
    name: String
    /// 值。
    value: String
}

/// 一个 HTTP 请求。
pub record Request {
    /// 方法。
    method: Method
    /// 出站时是完整的地址（`https://...`）；入站时是路径和查询（`/w?city=北京`）。
    url: String
    /// 头部。
    headers: List[Header]
    /// 正文，可以是空的。
    body: Bytes
    /// 出站时的超时；入站时没有意义。
    timeout: Duration
}

/// 一个 HTTP 回答。
pub record Response {
    /// 状态码，例如 200、404。
    status: U16
    /// 头部。
    headers: List[Header]
    /// 正文。
    body: Bytes
}

/// 网络失败。HTTP 的状态码（404、500 等）不是失败，在 `Response.status` 里。
pub choice NetErr {
    /// 地址不在这个包得到的网络权限里（x.pack 的 `allow net`）。要用的 key 不能用时，内容是 `key 名字`（net.md 3.1）。
    denied(addr: String)
    /// 地址写错了。
    bad_url(reason: String)
    /// 域名解析失败。
    dns
    /// 连接被拒绝，或者连不上。
    refused
    /// 证书或加密失败。
    tls
    /// 超过了请求的超时。
    timeout
    /// 连接中途断开。
    closed
    /// 回答的正文超过了宿主的上限。
    too_large
    /// `read` 只接受 GET、HEAD；改变外界的请求用 `send`。
    not_read
}

/// HTTP 客户端，由宿主提供（net.md 第 2 节）。
pub interface Http @1 {
    /// 发出 GET 请求，超时用 `default_timeout`。
    /// url: 完整的地址
    fn get(url: String) -> Result[Response, NetErr]
    /// 发出只读的请求（GET、HEAD），可以设头部和超时。别的方法返回 `NetErr.not_read`。
    /// req: 请求
    fn read(req: Request) -> Result[Response, NetErr]
    /// 发出会改变外界的请求（POST、PUT、PATCH、DELETE 等）。撤不回来，调用时要写 `fire`。
    /// req: 请求
    fn send(req: Request) -> Result[Response, NetErr] uses fire
}

/// 对外提供的 HTTP 服务。线写 `give web: std.net.Handler@1`，根包的 x.pack 写 `listen` 把端口接过来（net.md 第 4 节）。
pub interface Handler @1 {
    /// 处理一个请求。请求之间自动并发，规则同别的调用（concurrency.md 第 2 节）。
    /// req: 收到的请求
    fn handle(req: Request) -> Response
}

/// 出站请求默认的超时。
pub const default_timeout: Duration = 30s

/// GET 请求。
/// url: 完整的地址
pub fn Request.get(url: String) -> Request {
    return Request {
        method: Method.get,
        url: url,
        headers: [],
        body: "".bytes(),
        timeout: default_timeout,
    }
}

/// POST 请求，正文是文本。
/// url: 完整的地址
/// body: 正文
/// content_type: 正文的类型，例如 `application/json`
pub fn Request.post(url: String, body: String, content_type: String) -> Request {
    return Request {
        method: Method.post,
        url: url,
        headers: [Header { name: "content-type", value: content_type }],
        body: body.bytes(),
        timeout: default_timeout,
    }
}

/// 设一个头部，返回新的请求。已经有同名的（不分大小写）就换掉。
/// name: 头部的名字
/// value: 值
pub fn (r: Request) with_header(name: String, value: String) -> Request {
    const want = name.lower()
    var headers = r.headers.filter(|h| h.name.lower() != want)
    headers.push(Header { name: name, value: value })
    return Request {
        method: r.method,
        url: r.url,
        headers: headers,
        body: r.body,
        timeout: r.timeout,
    }
}

/// 在头部里放一个由宿主保管的 key，返回新的请求。程序看不到 key 的内容，发送时由宿主填上（net.md 3.1）。
/// header: 头部的名字，例如 `x-api-key`
/// key: key 的名字，要在 x.pack 里写 `allow key`
pub fn (r: Request) with_key(header: String, key: String) -> Request {
    return r.with_header(name: header, value: key_mark(key))
}

/// 用由宿主保管的 key 登录：`authorization: Bearer 加上 key`，返回新的请求（net.md 3.1）。
/// key: key 的名字，要在 x.pack 里写 `allow key`
pub fn (r: Request) with_bearer(key: String) -> Request {
    return r.with_header(name: "authorization", value: "Bearer \{key_mark(key)}")
}

/// 占位符，宿主发送时换成真正的 key。
fn key_mark(key: String) -> String {
    return "\u{1}\{key}\u{1}"
}

/// 正文当作 UTF-8 文本；不合法的字节换成 U+FFFD。
pub fn (r: Request) text() -> String {
    return text.decode_lossy(r.body)
}

/// 名字是 `name` 的第一个头部（不分大小写）。
/// name: 头部的名字
pub fn (r: Request) header(name: String) -> Option[String] {
    return find_header(headers: r.headers, name: name)
}

/// 路径：`url` 里 `?` 前面的部分。
pub fn (r: Request) path() -> String {
    return match text.find(s: r.url, part: "?") {
        some(i) => text.slice(s: r.url, start: 0, end: i)
        none => r.url
    }
}

/// 状态码 200、正文是文本的回答。
/// body: 正文
pub fn Response.of_text(body: String) -> Response {
    return Response {
        status: 200,
        headers: [Header { name: "content-type", value: "text/plain; charset=utf-8" }],
        body: body.bytes(),
    }
}

/// 状态码 200、正文是 JSON 的回答。
/// body: JSON 文本
pub fn Response.of_json(body: String) -> Response {
    return Response {
        status: 200,
        headers: [Header { name: "content-type", value: "application/json" }],
        body: body.bytes(),
    }
}

/// 只有状态码、没有正文的回答。
/// status: 状态码
pub fn Response.empty(status: U16) -> Response {
    return Response { status: status, headers: [], body: "".bytes() }
}

/// 正文当作 UTF-8 文本；不合法的字节换成 U+FFFD。
pub fn (r: Response) text() -> String {
    return text.decode_lossy(r.body)
}

/// 名字是 `name` 的第一个头部（不分大小写）。
/// name: 头部的名字
pub fn (r: Response) header(name: String) -> Option[String] {
    return find_header(headers: r.headers, name: name)
}

/// 状态码是不是 2xx。
pub fn (r: Response) is_ok() -> Bool {
    return r.status >= 200 and r.status < 300
}

fn find_header(headers: List[Header], name: String) -> Option[String] {
    const want = name.lower()
    for h in headers {
        if h.name.lower() == want {
            return some(h.value)
        }
    }
    return none
}

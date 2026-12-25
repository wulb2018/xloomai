// 标准库 std.net：HTTP 的出站与入站，边收边读的回答，WebSocket（spec/net.md）。
//
// 这里只有接口和类型。`Http`、`Live`、`Socket` 由宿主提供：线写 `need net: std.net.Http@1`，宿主在织入时把它接到
// 自己的 HTTP 客户端上，只放行这个包在 x.pack 里得到的地址（net.md 第 3 节）。测试时由测试文件里
// `give` 了 `Http` 的假线提供，不联网（testing.md 第 3 节）。

use std.system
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

/// 一个边收边读的回答的编号，`Live` 给的。只在打开它的那次调用结束以前有用。
pub distinct LiveId = I64

/// 边收边读的回答：状态码和头部已经到了，正文用 `next` 一块一块取。
pub record Opened {
    /// 取正文时用的编号。
    id: LiveId
    /// 状态码，例如 200、404。
    status: U16
    /// 头部。
    headers: List[Header]
}

/// 边收边读的 HTTP 客户端，由宿主提供（net.md 第 5 节）。回答很长、想来一点显示一点时用它，别的时候用 `Http`。
/// `Request.timeout` 是最多等多久没有新内容：连上、收到头部、每次等下一块，各算各的。
pub interface Live @1 {
    /// 发出只读的请求（GET），收到状态码和头部就返回。别的方法返回 `NetErr.not_read`。
    /// req: 请求
    fn open(req: Request) -> Result[Opened, NetErr]
    /// 发出会改变外界的请求（POST 等），收到状态码和头部就返回。撤不回来，调用时要写 `fire`。
    /// req: 请求
    fn open_send(req: Request) -> Result[Opened, NetErr] uses fire
    /// 等正文的下一块。`none` 是收完了。一块在哪里断开没有规律，可能断在一个汉字中间。
    /// id: `open` 给的编号
    fn next(id: LiveId) -> Result[Option[Bytes], NetErr]
    /// 不要了，提前关掉。打开它的那次调用结束时会自动关。
    /// id: `open` 给的编号
    fn close(id: LiveId)
}

/// 一个 WebSocket 连接的编号，`Socket` 给的。只在打开它的那次调用结束以前有用。
pub distinct SocketId = I64

/// WebSocket 的一条消息。
pub choice Message {
    /// 文字。
    text(body: String)
    /// 字节。
    bytes(body: Bytes)
}

/// WebSocket 客户端，由宿主提供（net.md 第 6 节）：连上以后，对方随时可以发消息过来。
pub interface Socket @1 {
    /// 连上。地址以 `wss://` 或 `ws://` 开头，头部照样可以设；`timeout` 是最多等多久连上。
    /// req: 请求，用 `Request.get(url)` 建
    fn connect(req: Request) -> Result[SocketId, NetErr] uses fire
    /// 等下一条消息，一直等到有为止。`none` 是对方关了连接。
    /// id: `connect` 给的编号
    fn next(id: SocketId) -> Result[Option[Message], NetErr]
    /// 发一条消息。
    /// id: `connect` 给的编号
    /// message: 消息
    fn send(id: SocketId, message: Message) -> Result[Unit, NetErr] uses fire
    /// 关掉连接。打开它的那次调用结束时会自动关。
    /// id: `connect` 给的编号
    fn close(id: SocketId)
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

/// 名字是 `name` 的第一个头部（不分大小写）。
/// name: 头部的名字
pub fn (o: Opened) header(name: String) -> Option[String] {
    return find_header(headers: o.headers, name: name)
}

/// 状态码是不是 2xx。
pub fn (o: Opened) is_ok() -> Bool {
    return o.status >= 200 and o.status < 300
}

/// 服务器推过来的一个事件（SSE）。大模型一个字一个字的回答就是这种格式。
pub record Event {
    /// 事件的名字，没有写时是 `message`。
    name: String
    /// 内容，多半是 JSON。OpenAI 兼容的接口最后一个是 `[DONE]`。
    data: String
    /// 编号，没有写过时是空的。
    id: String
}

/// 把一块一块的正文拆成事件（SSE）。网络上来的一块可能断在一行、一个字的中间，没收完的部分它先留着。
pub record EventReader {
    /// 还没有收完的一行。
    rest: List[Bytes]
    /// 上一块的最后一个字节是回车。
    after_cr: Bool
    /// 已经读过第一行。
    started: Bool
    name: String
    data: List[String]
    id: String
}

/// 建一个，从头开始读。
pub fn EventReader.new() -> EventReader {
    return EventReader { rest: [], after_cr: false, started: false, name: "", data: [], id: "" }
}

/// 喂进一块，返回到现在为止收完整的事件，可能一个都没有。
/// part: `Live.next` 给的一块
pub fn (var r: EventReader) feed(part: Bytes) -> List[Event] {
    var out: List[Event] = []
    const bytes = part.list()
    var start = 0
    // 回车加换行算一次换行，它们可能分在两块里。
    if r.after_cr and bytes.len() > 0 {
        set r.after_cr = false
        if bytes[0] == 10 {
            set start = 1
        }
    }
    var i = start
    while i < bytes.len() {
        const b = bytes[i]
        if b != 10 and b != 13 {
            set i = i + 1
            continue
        }
        r.rest.push(part.slice(start: start, end: i))
        const line = text.decode_lossy(Bytes.join(r.rest))
        r.rest.clear()
        match r.line(line) {
            some(e) => out.push(e)
            none => {}
        }
        set i = i + 1
        if b == 13 {
            if i == bytes.len() {
                set r.after_cr = true
            } else if bytes[i] == 10 {
                set i = i + 1
            }
        }
        set start = i
    }
    if start < bytes.len() {
        r.rest.push(part.slice(start: start, end: part.len()))
    }
    return out
}

/// 读一行。空行表示一个事件写完了。
fn (var r: EventReader) line(raw: String) -> Option[Event] {
    var line = raw
    if not r.started {
        set r.started = true
        if line.starts_with("\u{feff}") {
            set line = text.slice(s: line, start: 1, end: line.chars().len())
        }
    }
    if line.is_empty() {
        const name = r.name
        const data = r.data
        set r.name = ""
        set r.data = []
        if data.is_empty() {
            return none
        }
        return some(
            Event {
                name: if_empty(s: name, other: "message"),
                data: text.join(parts: data, sep: "\n"),
                id: r.id,
            },
        )
    }
    const at = text.find(s: line, part: ":")
    const field = match at {
        some(i) => text.slice(s: line, start: 0, end: i)
        none => line
    }
    var value = match at {
        some(i) => text.slice(s: line, start: i + 1, end: line.chars().len())
        none => ""
    }
    if value.starts_with(" ") {
        set value = text.slice(s: value, start: 1, end: value.chars().len())
    }
    // 冒号开头的是注释，多半用来保持连接；不认识的不管。
    if field == "data" {
        r.data.push(value)
    } else if field == "event" {
        set r.name = value
    } else if field == "id" and not value.contains("\u{0}") {
        set r.id = value
    }
    return none
}

fn if_empty(s: String, other: String) -> String {
    if s.is_empty() {
        return other
    }
    return s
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

/// 地址族。双栈监听必须由提供方显式支持。
pub choice Family {
    v4
    v6
    dual
}

/// 主机名或数字地址，不含端口、协议和凭据。
pub record Endpoint {
    host: String
    port: U16
}

/// 地址解析不产生连接授权。
pub interface Resolver @1 {
    fn resolve(
        target: Endpoint,
        family: Family,
        timeout_ms: I64,
    ) -> Result[List[Endpoint], system.SystemErr]
}

/// 仅选择已经核准的宿主配置，证书、代理凭据和私钥不交给 X。
pub record Route {
    proxy: Option[String]
    tls: Bool
}

/// 只可在原调用的配对键上消费一次。
pub distinct AcceptTicket = I64

/// 受管监听器的本地编号。
pub distinct ListenerId = I64

/// 新监听和接收请求需要独立的入站放行。
pub interface Listener @1 resource {
    fn open(
        local: Endpoint,
        family: Family,
        backlog: I64,
    ) -> Result[ListenerId, system.SystemErr] uses fire
    fn local_address(id: ListenerId) -> Result[Endpoint, system.SystemErr]
    fn accept(
        id: ListenerId,
        timeout_ms: I64,
    ) -> Result[Option[AcceptTicket], system.SystemErr] uses fire
    fn discard(id: ListenerId, ticket: AcceptTicket)
    fn close(id: ListenerId)
}

/// 主动连接与取走已接受的连接分开。
pub choice TcpOpen {
    connect(target: Endpoint, family: Family, route: Route, timeout_ms: I64)
    accepted(ticket: AcceptTicket)
}

/// 关闭读端、写端或两端。
pub choice Half {
    receive
    transmit
    both
}

/// 已连接流的本地编号。
pub distinct TcpId = I64

/// 无数据的等待超时与对端结束分开。
pub choice StreamRead {
    chunk(bytes: Bytes)
    timeout
    eof
}

/// 字节流，读取必须给出正容量。
pub interface Tcp @1 resource {
    fn open(request: TcpOpen) -> Result[TcpId, system.SystemErr] uses fire
    fn local_address(id: TcpId) -> Result[Endpoint, system.SystemErr]
    fn peer_address(id: TcpId) -> Result[Endpoint, system.SystemErr]
    fn set_nodelay(id: TcpId, enabled: Bool) -> Result[Unit, system.SystemErr] uses fire
    fn read(id: TcpId, capacity: I64, timeout_ms: I64) -> Result[StreamRead, system.SystemErr]
    fn write(id: TcpId, data: Bytes, timeout_ms: I64) -> Result[I64, system.SystemErr] uses fire
    fn shutdown(id: TcpId, side: Half) -> Result[Unit, system.SystemErr] uses fire
    fn close(id: TcpId)
}

/// 数据报边界是否确定。刚好填满缓冲并不证明完整。
pub choice Integrity {
    whole
    truncated
    unknown
}

/// 报文即使没有内容也有来源。
pub record Datagram {
    source: Endpoint
    body: Bytes
    integrity: Integrity
}

/// 本机接口由提供方按名称核权。
pub record Membership {
    group: String
    adapter: String
}

/// 已绑定数据报端点。
pub distinct UdpId = I64

/// 每次发送都要核对实际目标，接收时也要核对来源。
pub interface Udp @1 resource {
    fn open(local: Endpoint, family: Family) -> Result[UdpId, system.SystemErr] uses fire
    fn local_address(id: UdpId) -> Result[Endpoint, system.SystemErr]
    fn join(id: UdpId, membership: Membership) -> Result[Unit, system.SystemErr] uses fire
    fn leave(id: UdpId, membership: Membership) -> Result[Unit, system.SystemErr] uses fire
    fn set_hops(id: UdpId, hops: U8) -> Result[Unit, system.SystemErr] uses fire
    fn send(
        id: UdpId,
        target: Endpoint,
        body: Bytes,
        timeout_ms: I64,
    ) -> Result[Unit, system.SystemErr] uses fire
    fn receive(
        id: UdpId,
        capacity: I64,
        timeout_ms: I64,
    ) -> Result[Option[Datagram], system.SystemErr]
    fn close(id: UdpId)
}

/// 每个服务端交换只对应一个已接受的请求。
pub distinct ExchangeId = I64

/// 由宿主绑定具体监听地址、TLS 身份和协议，X 只处理本次交换。
pub interface Server @1 resource {
    fn open(timeout_ms: I64) -> Result[ExchangeId, system.SystemErr] uses fire
    fn request(id: ExchangeId) -> Result[Request, system.SystemErr]
    fn begin(
        id: ExchangeId,
        status: U16,
        headers: List[Header],
    ) -> Result[Unit, system.SystemErr] uses fire
    fn chunk(id: ExchangeId, body: Bytes) -> Result[Unit, system.SystemErr] uses fire
    fn finish(id: ExchangeId) -> Result[Unit, system.SystemErr] uses fire
    fn upgrade(id: ExchangeId, protocol: Option[String]) -> Result[Unit, system.SystemErr] uses fire
    fn next(id: ExchangeId, timeout_ms: I64) -> Result[Option[Message], system.SystemErr]
    fn send(id: ExchangeId, message: Message) -> Result[Unit, system.SystemErr] uses fire
    fn close(id: ExchangeId)
}

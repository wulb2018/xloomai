use std.json
use std.text
use std.encode
use std.hash

// 底层只收发一段字节。协商版本、通知和请求的次序、会话与回复匹配都由 X 控制。
record Exchange {
    credential: String
    target: json.Value
    channel: String
    start: Bool
    write: String
    read: Bool
    headers: Map[String, String]
    finish: Bool
}

record Servers {
    stamp: String
    root: Map[String, json.Value]
    endpoints: Map[String, json.Value]
}

fn read_servers(raw: String) -> Result[Servers, String] {
    const doc = as_json(raw)
    const root = json.get[Map[String, json.Value]](value: doc, path: "$") else {
        return err("mcp.json 需要是 JSON 对象。")
    }
    const all = json.get[Map[String, json.Value]](value: doc, path: "$.mcpServers") else {
        return err("无法读取 mcp.json。请检查 mcpServers 对象。")
    }
    return ok(Servers { stamp: fingerprint(raw), root: root, endpoints: all })
}

fn destination(server: json.Value) -> Result[String, String] {
    const url = field(v: server, key: "url")
    const command = field(v: server, key: "command")
    if command.is_empty() == url.is_empty() {
        return err("请提供 command 或 url 中的一种。")
    }
    if not command.is_empty() {
        const args = json.get[List[String]](value: server, path: "$.args").unwrap_or([])
        return ok("将启动本地程序，它有当前用户的权限。\n\{command}\n参数 \{json.encode(args)}")
    }
    if not url.starts_with("https://") and not url.starts_with(
        "http://127.0.0.1:",
    ) and not url.starts_with("http://localhost:") {
        return err("远程连接器只能使用 HTTPS。")
    }
    return ok("将访问 \{url}")
}

fn mcp_packet(
    call: Action,
    target: json.Value,
    step: I64,
    session: String,
    version: String,
    cursor: String,
) -> Exchange {
    var body = ""
    if step == 0 {
        set body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"X\",\"version\":\"1\"}}}"
    } else if step == 1 {
        set body = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}"
    } else if call.name == "connectors" {
        var params = "{}"
        if step > 2 {
            set params = "{\"cursor\":\{json.encode(cursor)}}"
        }
        set body = "{\"jsonrpc\":\"2.0\",\"id\":\{step},\"method\":\"tools/list\",\"params\":\{params}}"
    } else {
        const name = field(v: call.args, key: "tool")
        const args = json.get[json.Value](value: call.args, path: "$.args").unwrap_or(as_json("{}"))
        set body = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\{json.encode(name)},\"arguments\":\{json.encode(args)}}}"
    }
    var headers: Map[String, String] = Map.new()
    headers.insert(key: "accept", value: "application/json, text/event-stream")
    headers.insert(key: "content-type", value: "application/json")
    if not session.is_empty() {
        headers.insert(key: "mcp-session-id", value: session)
    }
    if not version.is_empty() {
        headers.insert(key: "mcp-protocol-version", value: version)
    }
    return Exchange {
        credential: credential_slot(name: field(v: call.args, key: "name"), target: target),
        target: target,
        channel: "external",
        start: step == 0,
        write: body,
        read: step != 1,
        headers: headers,
        finish: step == 2 and call.name != "connectors",
    }
}

// 继续同一次响应，不重复发包或重置截止时间。
fn event_read(finish: Bool) -> Panel {
    var channel = "http_next"
    if finish {
        set channel = "http_end"
    }
    return transfer(Exchange {
        credential: "",
        target: as_json("{}"),
        channel: channel,
        start: false,
        write: "",
        read: not finish,
        headers: Map.new(),
        finish: finish,
    })
}

fn mcp_reply(data: String, id: I64) -> Result[json.Value, String] {
    var lines = text.lines(data)
    if data.trim().starts_with("{") {
        set lines = [data]
    }
    for line in lines {
        var body = line.trim()
        if body.starts_with("data:") {
            set body = text.slice(s: body, start: 5, end: body.len()).trim()
        }
        const response = json.parse(body) else {
            continue
        }
        if field(v: response, key: "jsonrpc") == "2.0" and number(v: response, key: "id") == id {
            if json.get[json.Value](value: response, path: "$.error").is_ok() {
                return err("MCP 服务拒绝了请求。")
            }
            const value = json.get[json.Value](value: response, path: "$.result") else {
                return err("MCP 响应缺少结果。")
            }
            return ok(value)
        }
    }
    return err("没有收到与请求匹配的 MCP 回复。")
}

fn transfer(exchange: Exchange) -> Panel {
    return Panel {
        meter: "",
        message: "",
        image: "",
        review: false,
        screen: "",
        io: json.encode(exchange),
    }
}

fn credential_slot(name: String, target: json.Value) -> String {
    const raw = json.encode(target)
    if not raw.contains("\u{24}{key}") {
        return ""
    }
    const digest = encode.hex(hash.sha256("\{name}\n\{raw}".bytes()))
    return "c\{text.slice(s: digest, start: 0, end: 30)}"
}

fn key_screen(name: String, target: json.Value) -> Result[Panel, String] {
    const slot = credential_slot(name: name, target: target)
    if slot.is_empty() {
        return err("先在该连接器的 headers 或 env 里用 \u{24}{key} 标出要填凭据的位置。")
    }
    const detail = destination(target)?
    const url = field(v: target, key: "url")
    if url.starts_with("http://") {
        return err("带凭据的 HTTP 服务必须使用 HTTPS。")
    }
    return ok(
        screen_reply(
            "{\"vault\":\{json.encode(slot)},\"url\":\{json.encode(url)},\"name\":\{json.encode(name)},\"detail\":\{json.encode(detail)}}",
        ),
    )
}

record ConnectorResult {
    summary: String
    images: List[json.Value]
}

fn connector_image(data: String, mime: String, anthropic: Bool) -> Option[json.Value] {
    const raw = image_content(data: data, mime: mime)?
    return some(typed_picture(data: encode.base64(raw), mime: mime, anthropic: anthropic))
}

fn image_content(data: String, mime: String) -> Option[Bytes] {
    const raw = encode.from_base64(data)?
    if raw.len() < 12 {
        return none
    }
    const prefix = encode.hex(raw.slice(start: 0, end: 12))
    const matches = match mime {
        "image/png" => prefix.starts_with("89504e470d0a1a0a")
        "image/jpeg" => prefix.starts_with("ffd8ff")
        "image/gif" => prefix.starts_with("474946383761") or prefix.starts_with("474946383961")
        "image/webp" => prefix.starts_with("52494646") and prefix.ends_with("57454250")
        _ => false
    }
    if not matches {
        return none
    }
    return some(raw)
}

fn binary_size(data: String) -> String {
    const raw = encode.from_base64(data) else {
        return "数据损坏"
    }
    return "\{raw.len()} 字节"
}

// 仅提取工具结果中的可展示内容。服务自用的 _meta、二进制及未知块不进入文字消息。
fn connector_result(
    value: json.Value,
    anthropic: Bool,
    text_only: Bool,
    offset: I64,
    remaining: I64,
) -> Result[ConnectorResult, String] {
    if field(v: value, key: "resultType") == "input_required" {
        return err("连接器需要补充输入，暂不支持。")
    }
    var failed = false
    if json.get[json.Value](value: value, path: "$.isError").is_ok() {
        const flag = json.get[Bool](value: value, path: "$.isError") else {
            return err("连接器返回的错误标记无效。")
        }
        set failed = flag
    }
    var lines: List[String] = []
    var images: List[json.Value] = []
    var room = remaining
    const blocks = json.get[List[json.Value]](value: value, path: "$.content")
    if blocks.is_err() and json.get[json.Value](value: value, path: "$.content").is_ok() {
        return err("连接器返回的内容格式无效。")
    }
    for part in blocks.unwrap_or([]) {
        const kind = field(v: part, key: "type")
        const mime = field(v: part, key: "mimeType")
        if kind == "text" {
            lines.push(field(v: part, key: "text"))
        } else if kind == "image" {
            if failed {
                continue
            }
            const data = field(v: part, key: "data")
            if text_only {
                lines.push("（当前模型未接收图片。）")
            } else if offset + images.len() >= 16 or data.bytes().len() > room {
                lines.push("（图片超过本批附件限额，未附加。）")
            } else {
                const picture = connector_image(data: data, mime: mime, anthropic: anthropic) else {
                    lines.push("（图片数据损坏或格式不支持。）")
                    continue
                }
                var size = json.encode(picture).bytes().len()
                if offset + images.len() > 0 {
                    set size = size + 1
                }
                if size > room {
                    lines.push("（图片超过本批附件限额，未附加。）")
                    continue
                }
                set room = room - size
                images.push(picture)
                lines.push("（见本批第 \{offset + images.len()} 张图。）")
            }
        } else if kind == "audio" {
            const size = binary_size(field(v: part, key: "data"))
            lines.push("（声音，\{mime}，\{size}，未附加。）")
        } else if kind == "resource_link" {
            const name = field(v: part, key: "name")
            const about = field(v: part, key: "description")
            const uri = field(v: part, key: "uri")
            lines.push("（链接 \{name} \{about} \{uri}）")
        } else if kind == "resource" {
            const inside = object_of(v: part, key: "resource")
            const uri = field(v: inside, key: "uri")
            match json.get[String](value: inside, path: "$.text") {
                ok(words) => lines.push("\{uri}：\n\{words}")
                err(_) => {
                    const format = field(v: inside, key: "mimeType")
                    const size = binary_size(field(v: inside, key: "blob"))
                    lines.push("（文件 \{uri}，\{format}，\{size}，未附加。）")
                }
            }
        } else {
            lines.push("（未识别的内容类型 \{kind}。）")
        }
    }
    if lines.is_empty() {
        const structured = object_of(v: value, key: "structuredContent")
        if structured != json.Value.null {
            lines.push(json.encode(structured))
        } else if blocks.is_err() and not failed {
            return err("连接器未返回工具内容。")
        }
    }
    const summary = text.join(parts: lines, sep: "\n")
    if failed {
        if summary.trim().is_empty() {
            return err("连接器报告失败，未提供原因。")
        }
        return err(summary)
    }
    return ok(ConnectorResult { summary: summary, images: images })
}

// 只把连接参数写入新服务。申请理由、名称与动作属于本轮对话。
fn server_entry(args: json.Value) -> Result[json.Value, String] {
    destination(args)?
    var keys = ["command", "args", "env"]
    if field(v: args, key: "command").is_empty() {
        set keys = ["url", "headers"]
    }
    var entry: Map[String, json.Value] = Map.new()
    for key in keys {
        const item = object_of(v: args, key: key)
        if item != json.Value.null {
            entry.insert(key: key, value: item)
        }
    }
    const value = json.to_value(entry)
    if entry.get("args").is_some() and json.get[List[String]](
        value: value,
        path: "$.args",
    ).is_err() {
        return err("程序参数必须是文字列表。")
    }
    if entry.get("env").is_some() and json.get[Map[String, String]](
        value: value,
        path: "$.env",
    ).is_err() {
        return err("环境变量必须是文字键值对。")
    }
    if entry.get("headers").is_some() and json.get[Map[String, String]](
        value: value,
        path: "$.headers",
    ).is_err() {
        return err("请求头必须是文字键值对。")
    }
    return ok(value)
}

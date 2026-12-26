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
    endpoints: Map[String, json.Value]
}

fn read_servers(raw: String) -> Result[Servers, String] {
    const all = json.get[Map[String, json.Value]](value: as_json(raw), path: "$.mcpServers") else {
        return err("无法读取 mcp.json。请检查 mcpServers 对象。")
    }
    return ok(Servers { endpoints: all })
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
    return Panel { message: "", image: "", review: false, screen: "", io: json.encode(exchange) }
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

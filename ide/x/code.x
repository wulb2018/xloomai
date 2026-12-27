use std.json
use std.text
use std.encode
use std.process

fn frame(body: String) -> String {
    return "Content-Length: \{body.bytes().len()}\r\n\r\n\{body}"
}

// compiled 是项目的 build 子目录。保留原生分隔符给命令，只在构造 URI 时转义。
fn build_parent(root: String) -> Result[String, String] {
    if not root.ends_with("/build") and not root.ends_with("\\build") {
        return err("需要项目的 build 目录。")
    }
    const parent = text.slice(s: root, start: 0, end: root.chars().len() - 6)
    if parent.is_empty() or parent.contains("\u{0}") or parent.contains("\u{fffd}") {
        return err("项目目录无法无损表示。")
    }
    return ok(parent)
}

fn source_uri(root: String, path: String) -> Result[String, String] {
    const parent = build_parent(root)?
    var folder = parent
    if not folder.starts_with("/") {
        set folder = text.replace(s: parent, old: "\\", new: "/")
        if folder.starts_with("//?/UNC/") {
            set folder = text.replace(s: folder, old: "//?/UNC/", new: "//")
        } else if folder.starts_with("//?/") {
            set folder = text.replace(s: folder, old: "//?/", new: "")
        }
    }
    const parts = "\{folder}/\{path}".split("/").map(|s| encode.percent(s))
    const encoded = text.join(parts: parts, sep: "/")
    if folder.starts_with("//") {
        return ok("file:\{encoded}")
    }
    if folder.starts_with("/") {
        return ok("file://\{encoded}")
    }
    const drive = folder.split("/")[0]
    if drive.len() != 2 or not drive.ends_with(":") {
        return err("需要项目的绝对路径。")
    }
    const relative = text.join(parts: parts.skip(1), sep: "/")
    return ok("file:///\{drive}/\{relative}")
}

fn locate(lines: List[String], at: I64, name: String) -> Result[String, String] {
    if name.is_empty() or at < 1 or at > 1000000 {
        return err("请提供名字和行号。")
    }
    var best = 1000001
    var pos = ""
    for i in 0..lines.len() {
        const col = text.find(s: lines[i], part: name) else {
            continue
        }
        var distance = at - i - 1
        if distance < 0 {
            set distance = 0 - distance
        }
        if distance < best {
            set best = distance
            const last = name.split(".").last().unwrap_or("")
            // text.find 和 String.len 返回字节偏移，LSP 使用 UTF-16 码元。
            const prefix = text.decode(
                lines[i].bytes().slice(start: 0, end: col + name.len() - last.len()),
            ) else {
                return err("无法定位源码中的名字。")
            }
            var units = 0
            for c in prefix.chars() {
                set units = units + 1
                if text.code(c) > 65535 {
                    set units = units + 1
                }
            }
            set pos = ",\"position\":{\"line\":\{i},\"character\":\{units}},\"context\":{\"includeDeclaration\":true}"
        }
    }
    if pos.is_empty() {
        return err("源码里没有找到这个名字。")
    }
    return ok(pos)
}

fn lookup(
    root: String,
    files: Map[String, String],
    args: json.Value,
) -> Result[process.Call, String] {
    const path = field(v: args, key: "path")
    const body = files.get(path) else {
        return err("找不到这个文件。")
    }
    if not path.ends_with(".x") or not source_path(path) {
        return err("只能查询 X 源文件。")
    }
    const method = match field(v: args, key: "action") {
        "about" => "hover"
        "outline" => "documentSymbol"
        "implementations" => "implementation"
        "definition" => "definition"
        "references" => "references"
        _ => ""
    }
    if method.is_empty() {
        return err("查询类型无效。")
    }
    const uri = source_uri(root: root, path: path)?
    var extra = ""
    if method != "documentSymbol" {
        set extra = locate(
            lines: text.lines(body),
            at: number(v: args, key: "line"),
            name: field(v: args, key: "name"),
        )?
    }
    var stream = [
        frame(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"processId\":null,\"rootUri\":null,\"capabilities\":{}}}",
        ),
        frame("{\"jsonrpc\":\"2.0\",\"method\":\"initialized\",\"params\":{}}"),
        frame(
            "{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didOpen\",\"params\":{\"textDocument\":{\"uri\":\{json.encode(uri)},\"version\":1,\"languageId\":\"x\",\"text\":\{json.encode(body)}}}}",
        ),
        frame(
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"textDocument/\{method}\",\"params\":{\"textDocument\":{\"uri\":\{json.encode(uri)}}\{extra}}}",
        ),
        frame("{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"shutdown\",\"params\":null}"),
        frame("{\"jsonrpc\":\"2.0\",\"method\":\"exit\",\"params\":null}"),
    ]
    var req = process.Call.of(["lsp"])
    set req.input = text.join(parts: stream, sep: "").bytes()
    return ok(req)
}

// 消息体可以包含任意示例文字，包括另一个 Content-Length。按字节前进。
fn lsp_size(header: String) -> Result[I64, String] {
    var size = 0
    for row in header.split("\r\n") {
        const colon = text.find(s: row, part: ":") else {
            return err("语言服务器消息头无效。")
        }
        const key = text.decode(row.bytes().slice(start: 0, end: colon)).unwrap_or("")
        if key.lower() == "content-length" {
            const digits = text.decode(
                row.bytes().slice(start: colon + 1, end: row.len()),
            ).unwrap_or("").trim()
            if size != 0 or not digits.chars().all(|c| c >= '0' and c <= '9') {
                return err("语言服务器消息长度无效。")
            }
            set size = text.parse_int(digits).unwrap_or(0)
            if size <= 0 {
                return err("语言服务器消息长度无效。")
            }
        }
    }
    if size == 0 {
        return err("语言服务器未提供消息长度。")
    }
    return ok(size)
}

fn decoded_lsp(output: process.Output) -> Result[String, String] {
    if output.is_cut {
        return err("语言服务器输出已截断，请缩小查询范围。")
    }
    if output.code != 0 {
        return err("语言服务器异常退出，退出码 \{output.code}。")
    }
    const data = output.out
    var offset = 0
    var query_reply = ""
    while offset < data.len() {
        var boundary = offset
        while boundary + 4 <= data.len() and boundary - offset < 8192 {
            if data.get(boundary).unwrap_or(0) == 13 and data.slice(
                start: boundary,
                end: boundary + 4,
            ) == "\r\n\r\n".bytes() {
                break
            }
            set boundary = boundary + 1
        }
        if boundary + 4 > data.len() or boundary - offset >= 8192 {
            return err("语言服务器消息头不完整或过长。")
        }
        const header = text.decode(data.slice(start: offset, end: boundary)) else {
            return err("语言服务器消息头无效。")
        }
        const size = lsp_size(header)?
        const start = boundary + 4
        if size > data.len() - start {
            return err("语言服务器消息不完整。")
        }
        set offset = start + size
        const raw = text.decode(data.slice(start: start, end: offset)) else {
            return err("语言服务器消息不是 UTF-8。")
        }
        const packet = json.parse(raw) else {
            return err("语言服务器消息不是有效的 JSON。")
        }
        if number(v: packet, key: "id") == 2 {
            const success = json.get[json.Value](value: packet, path: "$.result").is_ok()
            const failure = json.get[json.Value](value: packet, path: "$.error").is_ok()
            if not query_reply.is_empty() or success == failure {
                return err("语言服务器查询回复重复或无效。")
            }
            set query_reply = json.encode(packet)
        }
    }
    if query_reply.is_empty() {
        return err("语言服务器没有返回查询结果。")
    }
    return ok(query_reply)
}

use std.json
use std.text
use std.encode
use std.process

fn frame(body: String) -> String {
    return "Content-Length: \{body.bytes().len()}\r\n\r\n\{body}"
}

fn source_uri(root: String, path: String) -> String {
    const plain = text.replace(s: root, old: "\\", new: "/")
    const base = text.replace(s: plain, old: "//?/", new: "")
    const folder = text.slice(s: base, start: 0, end: base.len() - 6)
    const parts = "\{folder}/\{path}".split("/").map(|s| encode.percent(s))
    const address = text.join(parts: parts, sep: "/")
    return text.replace(s: "file:///\{address}", old: "%3A", new: ":")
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
            const prefix = text.slice(s: lines[i], start: 0, end: col + name.len() - last.len())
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
    const uri = source_uri(root: root, path: path)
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

fn decoded_lsp(data: Bytes) -> Result[String, String] {
    for packet in text.decode_lossy(data).split("Content-Length: ") {
        const raw = packet.split("\r\n\r\n").get(1) else {
            continue
        }
        const result = as_json(raw)
        if number(v: result, key: "id") == 2 {
            return ok(json.encode(result))
        }
    }
    return err("语言服务器没有返回查询结果。")
}

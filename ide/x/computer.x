use std.json
use std.text
use std.fs
use std.os
use std.process
use std.encode
use std.time

fn local_path(path: String) -> String {
    return text.replace(s: path.trim(), old: "\\", new: "/")
}

fn private_piece(item: String) -> Bool {
    const value = item.lower()
    return value.starts_with(".") or value.starts_with("id_rsa") or value.starts_with(
        "id_ed25519",
    ) or value.contains("credential") or [
        "appdata",
        "programdata",
        "windows",
        "system volume information",
        "$recycle.bin",
        "xloom-studio",
        "mcp.json",
        "settings.json",
        "secrets.json",
    ].contains(value) or [".pem", ".key", ".pfx", ".p12", ".kdbx"].any(|ext| value.ends_with(ext))
}

fn file_ok(path: String) -> Bool {
    if path.len() < 5 or not path.contains(":/") or text.slice(s: path, start: 1, end: 3) != ":/" {
        return false
    }
    const inner = text.slice(s: path, start: 3, end: path.len())
    return safe_path(inner) and not inner.split("/").any(|p| private_piece(p))
}

fn editable(path: String) -> Bool {
    return [
        ".txt",
        ".md",
        ".csv",
        ".tsv",
        ".log",
        ".json",
        ".xml",
        ".yaml",
        ".yml",
        ".toml",
        ".ini",
    ].any(|ext| path.lower().ends_with(ext))
}

fn disk_action(kind: String) -> Bool {
    return [
        "list_folder",
        "read_computer_file",
        "search_folder",
        "change_file",
        "run_program",
    ].contains(kind)
}

fn web_action(kind: String) -> Bool {
    return kind == "read_web" or kind == "search_web"
}

fn remote_target(call: Action) -> Result[json.Value, String] {
    var url = field(v: call.args, key: "url")
    if call.name == "search_web" {
        const query = encode.percent(field(v: call.args, key: "words"))
        set url = "https://www.bing.com/search?q=\{query}"
    }
    if not url.starts_with("https://") and not url.starts_with("http://") {
        return err("请提供完整的网页地址。")
    }
    return ok(as_json("{\"url\":\{json.encode(url)}}"))
}

fn plain_page(body: String) -> String {
    var lines: List[String] = []
    var skip = false
    for section in body.split("<") {
        const parts = section.split(">")
        const tag = parts[0].lower()
        if tag.starts_with("script") or tag.starts_with("style") {
            set skip = true
        }
        if tag == "/script" or tag == "/style" {
            set skip = false
        }
        if skip {
            continue
        }
        const words = parts.last().unwrap_or("").trim()
        if not words.is_empty() {
            lines.push(words)
        }
        if tag.starts_with("a ") and tag.contains("href=\"") {
            lines.push(section.split("href=\"").get(1).unwrap_or("").split("\"")[0])
        }
        if lines.len() > 1000 {
            break
        }
    }
    return text.replace(s: text.join(parts: lines, sep: " "), old: "&amp;", new: "&")
}

fn allowed_program(exe: String) -> Bool {
    const name = exe.split("/").last().unwrap_or("").lower()
    return not (not file_ok(exe) or not name.ends_with(".exe") or exe.contains("..") or [
        "cmd.",
        "powershell",
        "pwsh",
        "python",
        "node",
        "npm",
        "cscript",
        "wscript",
        "bash",
        "wsl",
        "mshta",
        "rundll",
        "regsvr",
        "msbuild",
        "gcc",
        "rustc",
        "cargo",
        "java",
        "deno",
        "perl",
        "ruby",
        "php",
        "dotnet",
        "sh.",
        "git-bash",
    ].any(|prefix| name.starts_with(prefix)))
}

fn isolated(call: Action, bin: String) -> Result[json.Value, String] {
    const path = local_path(field(v: call.args, key: "path"))
    var args = ["--control"]
    if call.name == "run_program" {
        const exe = local_path(field(v: call.args, key: "program"))
        if not allowed_program(exe) {
            return err("请使用可执行程序的完整路径，不可指定命令行或其他语言工具。")
        }
        args.push("--allow-program")
        args.push("xide.Program.executable=\{exe}")
        const folder = local_path(field(v: call.args, key: "folder"))
        if not file_ok(folder) {
            return err("请指定普通工作文件夹的完整路径。")
        }
        args.push("--allow-read")
        args.push("xide.Program.directory=\{folder}")
        args.push("\{bin}/xide.Program.xs")
    } else {
        if not file_ok(path) {
            return err("请使用完整路径，不能读取私有目录和凭据。")
        }
        var folder = path
        if call.name == "change_file" or call.name == "read_computer_file" {
            const leaf = path.split("/").last().unwrap_or("")
            set folder = text.slice(s: path, start: 0, end: path.len() - leaf.len() - 1)
            if not file_ok(folder) {
                return err("不能授权整个磁盘。")
            }
        }
        if call.name == "change_file" {
            args.push("--allow-write")
        } else {
            args.push("--allow-read")
        }
        args.push("xide.Documents.directory=\{folder}")
        args.push("\{bin}/xide.Documents.xs")
    }
    return ok(json.to_value(ProcessSpec { command: installed_host(bin)?, args: args }))
}

fn system_packet(call: Action, target: json.Value, step: I64) -> Exchange {
    var op = Exchange {
        credential: "",
        target: target,
        channel: "external",
        start: step == 0,
        finish: false,
        write: "",
        read: true,
        headers: Map.new(),
    }
    if web_action(call.name) {
        set op.channel = "get"
        set op.finish = true
        return op
    }
    if step == 2 {
        var name = "xide.Documents"
        if call.name == "run_program" {
            set name = "xide.Program"
        }
        const raw = json.encode(call.args)
        set op.write = "{\"op\":\"call\",\"id\":5,\"strand\":\{json.encode(name)},\"tool\":\"perform\",\"args\":{\"kind\":\{json.encode(call.name)},\"input\":\{json.encode(raw)}},\"limit_ms\":40000}"
    }
    return op
}

/// 仅允许查看本级普通文件和目录名。实际放行绑定已核验的目录对象。
strand Listing @1 {
    need directory: os.Directory@1

    /// 每次放行只列一次，不跟随链接，不读取文件内容。
    tool names() -> Result[List[String], String] {
        const entries = directory.entries(os.Relative { names: [] }) else {
            return err("无法读取目录。")
        }
        var items: List[String] = []
        for entry in entries {
            const name = entry.name.strict() else {
                continue
            }
            if private_piece(name) {
                continue
            }
            if entry.info.kind == os.NodeKind.directory {
                items.push("\{name}/")
            } else if entry.info.kind == os.NodeKind.regular {
                items.push(name)
            }
            if items.len() >= 300 {
                break
            }
        }
        return ok(items)
    }
}

/// 一个操作启动一根独立的线，只拿到用户确认的目录或程序。
strand Documents @1 {
    need directory: fs.Folder@1

    /// 执行一次已经获准的文件操作。
    /// kind: 文件工具名
    /// input: 参数
    tool perform(kind: String, input: String) -> String uses fire {
        const args = as_json(input)
        const path = local_path(field(v: args, key: "path"))
        const leaf = path.split("/").last().unwrap_or("")
        if not file_ok(path) {
            return "文件路径无效或属于私有文件。"
        }
        if kind == "list_folder" {
            const entries = directory.list("") else |why| {
                return "无法列目录。\{why}"
            }
            return json.encode(entries.filter(|e| not private_piece(e.name())).take(300))
        }
        if kind == "search_folder" {
            const term = field(v: args, key: "text")
            if term.is_empty() {
                return "需要查找的文字。"
            }
            var dirs = [""]
            var found: List[String] = []
            var index = 0
            var inspected = 0
            while index < dirs.len() and index < 200 and found.len() < 100 {
                const entries = directory.list(dirs[index]).unwrap_or([])
                set index = index + 1
                for e in entries {
                    if private_piece(e.name()) {
                        continue
                    }
                    if e.is_folder {
                        dirs.push(e.path)
                    }
                    if e.path.contains(term) {
                        found.push(e.path)
                    } else if not e.is_folder and e.size < 100000 and inspected < 200 {
                        set inspected = inspected + 1
                        if directory.read_text(e.path).unwrap_or("").contains(term) {
                            found.push(e.path)
                        }
                    }
                    if found.len() >= 100 {
                        break
                    }
                }
            }
            return json.encode(found)
        }
        if kind == "read_computer_file" {
            if leaf.lower().ends_with(
                ".png",
            ) or leaf.lower().ends_with(".jpg") or leaf.lower().ends_with(
                ".jpeg",
            ) {
                const entry = directory.about(leaf) else {
                    return "无法读取图片。"
                }
                if entry.size > 520000 {
                    return "图片超过 520000 字节。"
                }
                const data = directory.read(path: leaf, start: 0, len: entry.size) else {
                    return "无法读取图片。"
                }
                return encode.base64(data)
            }
            const data = directory.read_text(leaf) else |why| {
                return "无法读取文本。\{why}"
            }
            return clipped(s: data, limit: 24000)
        }
        if kind != "change_file" {
            return "操作无效。"
        }
        const action = field(v: args, key: "action")
        if action == "folder" {
            const result = fire directory.make_folder(leaf)
                compensate none
            return json.encode(result)
        }
        if not editable(leaf) {
            return "只能更改普通文档文件。"
        }
        if action == "move" {
            const to = local_path(field(v: args, key: "to"))
            const prefix = text.slice(s: path, start: 0, end: path.len() - leaf.len())
            if not file_ok(to) or not editable(to) or not to.starts_with(prefix) {
                return "目标必须在当前文件夹内。"
            }
            const moved = fire directory.rename(
                path: leaf,
                to: text.slice(s: to, start: prefix.len(), end: to.len()),
            )
                compensate none
            return json.encode(moved)
        }
        if action == "bin" {
            const moved = fire directory.remove(leaf)
                compensate none
            return json.encode(moved)
        }
        if action == "write" {
            if not json.get[String](value: args, path: "$.content").is_ok() {
                return "缺少文件内容。"
            }
            if directory.about(leaf).is_ok() {
                const now = time.unix_ms(time.now())
                const dir = fire directory.make_folder("X-Recovery/\{now}")
                    compensate none
                if not dir.is_ok() {
                    return "无法保存原文件，已停止。"
                }
                const old = fire directory.rename(path: leaf, to: "X-Recovery/\{now}/\{leaf}")
                    compensate none
                if not old.is_ok() {
                    return "移至 X-Recovery/\{now}/\{leaf} 的结果 \{json.encode(old)}"
                }
            }
            const data = json.get[String](value: args, path: "$.content") else {
                return "缺少文件内容。"
            }
            const result = fire directory.write(path: leaf, data: data.bytes())
                compensate none
            return json.encode(result)
        }
        return "无效操作。"
    }
}

/// 只运行指定程序。
strand Program @1 {
    need executable: process.Program@1
    need directory: fs.Folder@1

    /// 运行获准的程序，参数不经命令行拼接。
    /// kind: 工具类型
    /// input: 参数
    tool perform(kind: String, input: String) -> String uses fire {
        if kind != "run_program" {
            return "操作无效。"
        }
        const args = json.get[List[String]](value: as_json(input), path: "$.args") else {
            return "需要参数列表。"
        }
        var req = process.Call.of(args)
        set req.folder = some(directory.place())
        set req.limit = 30s
        const ran = fire executable.run(req)
            compensate none
        const result = ran else |why| {
            return "启动失败。\{why}"
        }
        return "退出码 \{result.code}\n\{text.decode_lossy(result.out)}\n\{text.decode_lossy(result.err)}"
    }
}

record Operation {
    id: I64
    command: String
    folder: String
    seconds: I64
    stop: Bool
}

fn shell_action(name: String) -> Bool {
    return name == "command" or name == "command_output"
}

fn command_spec(call: Action, serial: I64, default_folder: String) -> Result[Operation, String] {
    var id = number(v: call.args, key: "id")
    var folder = ""
    var command = ""
    var stop = false
    var seconds = number(v: call.args, key: "wait_seconds")
    if call.name == "command" {
        set id = serial
        set command = field(v: call.args, key: "command").trim()
        set folder = local_path(field(v: call.args, key: "folder"))
        if folder.is_empty() {
            set folder = default_folder
        } else if not file_ok(folder) {
            return err("命令工作目录无效。")
        }
        if command.is_empty() or command.len() > 32000 {
            return err("命令不能为空或过长。")
        }
        set seconds = json.get[I64](value: call.args, path: "$.wait_seconds").unwrap_or(120)
    } else {
        set stop = json.get[Bool](value: call.args, path: "$.stop").unwrap_or(false)
    }
    if seconds < 0 or seconds > 600 or id < 1 {
        return err("请检查任务编号和等待秒数。")
    }
    return ok(Operation { id: id, folder: folder, command: command, seconds: seconds, stop: stop })
}

record PdfRequest {
    path: String
    picture: Bool
    first: I64
    last: I64
}

fn is_pdf(call: Action) -> Bool {
    return call.name == "read_computer_file" and field(
        v: call.args,
        key: "path",
    ).lower().ends_with(".pdf")
}

fn pdf_request(call: Action) -> Result[PdfRequest, String] {
    const path = local_path(field(v: call.args, key: "path"))
    if not file_ok(path) {
        return err("PDF 路径不允许。")
    }
    const pages = field(v: call.args, key: "pages").trim()
    const picture = json.get[Bool](value: call.args, path: "$.picture").unwrap_or(false)
    var first = 1
    var last = 500
    if picture {
        set last = 1
    }
    if not pages.is_empty() {
        const pair = pages.split("-")
        if pair.len() > 2 {
            return err("请写页码或页码范围。")
        }
        set first = text.parse_int(pair[0]).unwrap_or(0)
        set last = text.parse_int(pair.last().unwrap_or("")).unwrap_or(0)
    }
    if first < 1 or last < first or last > 1000000 or (picture and last - first >= 5) {
        return err("页码无效，图片一次最多 5 页。")
    }
    return ok(PdfRequest { path: path, picture: picture, first: first, last: last })
}

/// 桌面只报告终态，不在状态检查中读取进程输出。
pub record ProcessExit {
    id: I64
    code: I64
}

// 后台结果只能送回启动时的工作区和模型连接。
record CommandOwner {
    anonymous: I64
    project: String
    link: Connection
    model: String
}

record RunningCommand {
    id: I64
    owner: CommandOwner
    exit: Option[I64]
    reported: Bool
}

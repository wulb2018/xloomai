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
    const pieces = disk_parts(path) else {
        return false
    }
    return not pieces.any(|p| private_piece(p))
}

// String.len() 按 UTF-8 字节计，text.slice 按字符计。这里按目录段处理。
fn file_parent(path: String) -> String {
    const parts = path.split("/")
    return text.join(parts: parts.take(parts.len() - 1), sep: "/")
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
    if is_pdf(call) {
        pdf_request(call)?
        const exe = installed_tool(bin: bin, stem: "xstudio")?
        args.push("--allow-program")
        args.push("xide.Pdf.decoder=\{exe}")
        args.push("\{bin}/xide.Pdf.xs")
    } else if call.name == "run_program" {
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
            set folder = file_parent(path)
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

// 身份由本机提供方产生，只在当前审批与启动之间传递，不从工具参数解码。
record FileGuard {
    path: String
    stamp: String
}

record GuardedProcess {
    command: String
    args: List[String]
    file_guard: FileGuard
}

fn inspect_file(path: String) -> Exchange {
    return Exchange {
        channel: "file_metadata",
        credential: "",
        target: as_json("{}"),
        start: true,
        finish: true,
        write: path,
        read: true,
        headers: Map.new(),
    }
}

fn bind_file(call: Action, launch: String, receipt: String) -> Option[String] {
    const target = pdf_request(call) else {
        return none
    }
    const spec = json.decode[ProcessSpec](launch) else {
        return none
    }
    const packet = as_json(receipt)
    const stamp = field(v: packet, key: "stamp")
    if not field(v: packet, key: "error").is_empty() or stamp.is_empty() or stamp.len() > 1024 {
        return none
    }
    return some(json.encode(GuardedProcess {
        command: spec.command,
        args: spec.args,
        file_guard: FileGuard { path: target.path, stamp: stamp },
    }))
}

fn review_document(call: Action) -> Panel {
    const target = pdf_request(call) else |why| {
        return say(why)
    }
    var pages = "第 \{target.first} 页"
    if target.last != target.first {
        set pages = "第 \{target.first} 至 \{target.last} 页（最多到末页）"
    }
    var content = "文字（最多 30000 个字符，本机提取时可能读取整份文档）"
    if target.picture {
        set content = "页面图"
    }
    return inspection(
        "请求确认 · 读取 PDF\n\{target.path}\n将\{pages}的\{content}发给模型。\n已核对文件身份，尚未读取正文。若文件已替换，需要重新申请。\n/确认 执行，/取消 停止。",
    )
}

fn system_packet(call: Action, target: json.Value, step: I64) -> Exchange {
    var op = Exchange {
        credential: "",
        target: target,
        channel: "local_tool",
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
        } else if is_pdf(call) {
            set name = "xide.Pdf"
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
            const prefix = "\{file_parent(path)}/"
            if not file_ok(to) or not editable(to) or not to.starts_with(prefix) {
                return "目标必须在当前文件夹内。"
            }
            const moved = fire directory.rename(
                path: leaf,
                to: text.join(parts: to.split("/").skip(path.split("/").len() - 1), sep: "/"),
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
    ).trim().lower().ends_with(".pdf")
}

fn pdf_request(call: Action) -> Result[PdfRequest, String] {
    const path = local_path(field(v: call.args, key: "path"))
    if not file_ok(path) {
        return err("PDF 路径不允许。")
    }
    if json.get[json.Value](value: call.args, path: "$.pages").is_ok() and json.get[String](
        value: call.args,
        path: "$.pages",
    ).is_err() {
        return err("请用文字指定 PDF 页码。")
    }
    if json.get[json.Value](value: call.args, path: "$.picture").is_ok() and json.get[Bool](
        value: call.args,
        path: "$.picture",
    ).is_err() {
        return err("PDF 图片选项应为布尔值。")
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

fn pdf_failure(why: String) -> String {
    return "{\"error\":\{json.encode(why)}}"
}

/// 仅在批准读取后按需启动，不授予项目和工作目录。
strand Pdf @1 {
    need decoder: process.Program@1

    /// 读取指定 PDF 页码的文字或页面图。
    /// kind: 仅允许 read_computer_file
    /// input: 原始请求，由本线复核并转换为解码参数
    tool perform(kind: String, input: String) -> String uses fire {
        const call = Action { id: "", name: kind, args: as_json(input) }
        if not is_pdf(call) {
            return pdf_failure("只支持读取 PDF。")
        }
        const target = pdf_request(call) else |why| {
            return pdf_failure(why)
        }
        var request = process.Call.of(["--pdf-decode"])
        set request.input = json.encode(target).bytes()
        set request.limit = 30s
        const result = fire decoder.run(request)
            compensate none
        const output = result else |why| {
            return pdf_failure("文档读取未完成。\{why}")
        }
        if not output.is_ok() or output.is_cut or output.out.len() > 1048576 {
            return pdf_failure("文档解码进程失败或输出不完整。")
        }
        const raw = text.decode(output.out) else {
            return pdf_failure("文档解码回复无效。")
        }
        return raw
    }
}

record PdfReply {
    report: String
    images: List[json.Value]
}

fn pdf_reply(target: PdfRequest, data: String, anthropic: Bool) -> Result[PdfReply, String] {
    const packet = as_json(data)
    if json.get[json.Value](value: packet, path: "$.error").is_ok() {
        const why = field(v: packet, key: "error")
        if not why.is_empty() {
            return err(why)
        }
        return err("文档解码回复无效。")
    }
    const has_pages = json.get[json.Value](value: packet, path: "$.pages").is_ok()
    const has_images = json.get[json.Value](value: packet, path: "$.images").is_ok()
    if has_pages == has_images or has_images != target.picture {
        return err("PDF 回复内容类型不符。")
    }
    const count = number(v: packet, key: "count")
    if count < target.first or number(v: packet, key: "first") != target.first {
        return err("PDF 页码与请求不符。")
    }
    var end = target.last
    if count < end {
        set end = count
    }
    const expected = end - target.first + 1
    var images: List[json.Value] = []
    if target.picture {
        const pictures = json.get[List[String]](value: packet, path: "$.images") else {
            return err("缺少 PDF 页面图。")
        }
        if pictures.len() != expected {
            return err("PDF 页面图数量不符。")
        }
        var bytes = 0
        for png in pictures {
            const raw = image_content(data: png, mime: "image/png") else {
                return err("PDF 页面图格式无效。")
            }
            set bytes = bytes + raw.len()
            if bytes > 600000 {
                return err("图片过大，请缩小页码范围。")
            }
            images.push(
                typed_picture(data: encode.base64(raw), mime: "image/png", anthropic: anthropic),
            )
        }
        return ok(PdfReply { report: "共 \{count} 页，附 \{images.len()} 张图。", images: images })
    }
    const pages = json.get[List[String]](value: packet, path: "$.pages") else {
        return err("缺少 PDF 页文字。")
    }
    if pages.is_empty() or pages.len() > expected {
        return err("PDF 页文字数量不符。")
    }
    var lines = ["共 \{count} 页，附 0 张图。"]
    var chars = 0
    for i in 0..pages.len() {
        set chars = chars + pages[i].chars().len()
        lines.push("第 \{target.first + i} 页\n\{pages[i]}")
    }
    if chars > 30000 or (pages.len() < expected and chars < 30000) {
        return err("PDF 页文字超限或不完整。")
    }
    return ok(PdfReply { report: text.join(parts: lines, sep: "\n"), images: [] })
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

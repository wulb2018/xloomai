use std.media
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
    return value.starts_with(".") or (
        value.starts_with("x-write-")
        and value.ends_with(".tmp")
    ) or value.starts_with("id_rsa") or value.starts_with(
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

record ProgramOptions {
    folder: String
    args: List[String]
}

// 与原版一致，未提供参数列表表示零个参数。明确提供的错误值不能触发默认行为。
fn program_options(input: json.Value) -> Result[ProgramOptions, String] {
    const fields = json.get[Map[String, json.Value]](value: input, path: "$") else {
        return err("程序选项需要 JSON 对象。")
    }
    var args: List[String] = []
    if fields.get("args").is_some() {
        const values = json.get[List[String]](value: input, path: "$.args") else {
            return err("需要参数列表。")
        }
        set args = values
    }
    var folder = ""
    if fields.get("folder").is_some() {
        set folder = local_path(field(v: input, key: "folder"))
        if not file_ok(folder) {
            return err("请指定普通工作文件夹的完整路径。")
        }
    }
    return ok(ProgramOptions { folder: folder, args: args })
}

fn isolated(call: Action, bin: String) -> Result[json.Value, String] {
    const path = local_path(field(v: call.args, key: "path"))
    var args = ["--control"]
    if is_pdf(call) {
        pdf_request(call)?
        const exe = installed_tool(bin: bin, stem: "x-document")?
        args.push("--allow-program")
        args.push("xide.Pdf.decoder=\{exe}")
        args.push(image_path(bin: bin, file: "xide.Pdf.xs"))
    } else if call.name == "run_program" {
        const exe = local_path(field(v: call.args, key: "program"))
        if not allowed_program(exe) {
            return err("请使用可执行程序的完整路径，不可指定命令行或其他语言工具。")
        }
        args.push("--allow-program")
        args.push("xide.Program.executable=\{exe}")
        const options = program_options(call.args)?
        if not options.folder.is_empty() {
            args.push("--allow-read")
            args.push("xide.Program.directory=\{options.folder}")
        }
        args.push(image_path(bin: bin, file: "xide.Program.xs"))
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
        args.push(image_path(bin: bin, file: "xide.Documents.xs"))
    }
    return ok(
        json.to_value(ProcessSpec { command: installed_host(bin)?, args: args, copy_data: "" }),
    )
}

// 身份由本机提供方产生，只在当前审批与启动之间传递，不从工具参数解码。
record FileGuard {
    path: String
    stamp: String
    change: Bool
}

record GuardedProcess {
    command: String
    args: List[String]
    file_guard: FileGuard
}

fn guarded_file(call: Action) -> Bool {
    return call.name == "read_computer_file" or (
        call.name == "change_file"
        and ["move", "bin", "write"].contains(field(v: call.args, key: "action"))
    )
}

fn inspect_file(call: Action) -> Exchange {
    const path = local_path(field(v: call.args, key: "path"))
    var channel = "file_metadata"
    if call.name == "change_file" and field(v: call.args, key: "action") == "write" {
        set channel = "file_slot"
    }
    return Exchange {
        channel: channel,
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
    if not guarded_file(call) {
        return none
    }
    const path = local_path(field(v: call.args, key: "path"))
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
        file_guard: FileGuard { path: path, stamp: stamp, change: call.name == "change_file" },
    }))
}

fn review_document(call: Action) -> Panel {
    if not is_pdf(call) {
        var hint = "此操作的结果将发给所选模型。"
        if call.name == "change_file" {
            set hint = "覆盖前把旧文件移入同目录的 X-Recovery，删除会送入系统回收站。"
        }
        return inspection("请求确认 · \{call.name}\n\{hint}\n\{json.pretty(call.args)}\n/确认 执行，/取消 停止。")
    }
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

    // 只把明确的 missing 当成空位。查询被拒绝时不能直接覆盖。
    fn document_state(name: String) -> Result[Option[fs.Entry], String] {
        const entry = directory.about(name) else |why| {
            match why {
                missing(_) => {
                    return ok(none)
                }
                _ => {
                    return err("无法核对文件，已停止。")
                }
            }
        }
        if entry.is_folder {
            return err("此操作只允许普通文档文件。")
        }
        return ok(some(entry))
    }

    // 单次确认使用的文档写入。先准备完整内容，再用不覆盖的改名发布。
    fn publish_document(leaf: String, data: Bytes) -> String uses fire {
        const before = document_state(leaf) else |why| {
            return why
        }
        const key = "\{time.now().unix_ns}-\{time.to_ns(time.monotonic())}"
        const staged = "X-Write-\{key}.tmp"
        if document_state(staged) != ok(none) {
            return "无法准备新文件，已停止。"
        }
        const saved = fire directory.write(path: staged, data: data)
            compensate none
        if not saved.is_ok() {
            return "准备写入失败，原文件未移动。请核对 \{staged}。"
        }
        if document_state(leaf) != ok(before) {
            return "文件发生变化，未发布。请核对 \{staged}。"
        }
        var backup = ""
        if before.is_some() {
            set backup = "X-Recovery/\{key}/\{leaf}"
            const moved = fire directory.rename(path: leaf, to: backup)
                compensate none
            if not moved.is_ok() {
                return "备份未确认，未发布。请核对原件、\{backup} 和 \{staged}。"
            }
        }
        const published = fire directory.rename(path: staged, to: leaf)
            compensate none
        if not published.is_ok() {
            return "发布未确认，请核对目标、\{staged} 和备份 \{backup}，不要自动重试。"
        }
        return json.encode(published)
    }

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
        if action == "move" or action == "bin" {
            const current = directory.about(leaf) else {
                return "找不到要操作的文件。"
            }
            if current.is_folder {
                return "此操作只允许普通文档文件。"
            }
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
            const data = json.get[String](value: args, path: "$.content") else {
                return "缺少文件内容。"
            }
            const report = fire publish_document(leaf: leaf, data: data.bytes())
                compensate none
            return report
        }
        return "无效操作。"
    }
}

/// 只运行指定程序。
strand Program @1 {
    need executable: process.Program@1
    need directory: fs.Folder@1 optional

    var working_folder: Option[String] = none

    during directory {
        do bind_working_folder(directory.place())
    }

    act bind_working_folder(path: String) {
        forward {
            set working_folder = copy(some(path))
        }
        backward {
            set working_folder = none
        }
    }

    /// 运行获准的程序，参数不经命令行拼接。
    /// kind: 工具类型
    /// input: 参数
    tool perform(kind: String, input: String) -> String uses fire {
        if kind != "run_program" {
            return "操作无效。"
        }
        const options = program_options(as_json(input)) else |why| {
            return why
        }
        var req = process.Call.of(options.args)
        if not options.folder.is_empty() {
            if working_folder == none {
                return "工作目录未获放行。"
            }
            set req.folder = working_folder
        }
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

fn is_pdf(call: Action) -> Bool {
    return call.name == "read_computer_file" and field(
        v: call.args,
        key: "path",
    ).trim().lower().ends_with(".pdf")
}

fn pdf_request(call: Action) -> Result[media.PdfRequest, String] {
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
    return ok(media.PdfRequest { path: path, picture: picture, first: first, last: last })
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
        const job = target.command() else |why| {
            return pdf_failure(why)
        }
        // 解码进程没有桌面配置。错误文字跟随当前镜像，不影响独立的 PDF 调用。
        var request = job
        request.args.push(image_edition)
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

fn pdf_reply(target: media.PdfRequest, data: String, anthropic: Bool) -> Result[PdfReply, String] {
    const document = target.read_reply(data)?
    var images: List[json.Value] = []
    for raw in document.images {
        images.push(
            typed_picture(data: encode.base64(raw), mime: "image/png", anthropic: anthropic),
        )
    }
    var lines = ["共 \{document.count} 页，附 \{images.len()} 张图。"]
    for i in 0..document.pages.len() {
        lines.push("第 \{document.first + i} 页\n\{document.pages[i]}")
    }
    return ok(PdfReply { report: text.join(parts: lines, sep: "\n"), images: images })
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

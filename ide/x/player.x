use std.json
use std.project
use std.web
use std.window

record Appearance {
    title: String
    width: I64
    height: I64
    resizable: Bool
}

fn appearance(pages: Map[String, String], name: String) -> Result[Appearance, String] {
    const raw = pages.get("app.json") else {
        return ok(Appearance { title: name, width: 434, height: 490, resizable: true })
    }
    const v = as_json(raw)
    const title = field(v: v, key: "title").trim()
    const width = number(v: v, key: "width")
    const height = number(v: v, key: "height")
    if title.is_empty() or title.chars().len() > 40 or title.starts_with(
        ".",
    ) or title.ends_with(".") or title.chars().any(
        |c| c < ' ' or "\\/:*?\"<>|".contains("\{c}"),
    ) {
        return err("ui/app.json 的 title 要能用作文件名，长度为 1 到 40 个字。")
    }
    if width < 240 or width > 1600 or height < 200 or height > 1100 {
        return err("ui/app.json 的 width 应为 240 到 1600，height 应为 200 到 1100。")
    }
    return ok(
        Appearance {
            title: title,
            width: width,
            height: height,
            resizable: json.get[Bool](value: v, path: "$.resizable").unwrap_or(true),
        },
    )
}

record Surface {
    look: Appearance
    name: String
    permissions: json.Value
    pages: Map[String, String]
    images: List[project.Image]
    methods: Map[String, List[String]]
}

// copy_data 只用于试运行，写明用哪个应用的数据。宿主把已存的数据复制到临时目录，
// 应用在副本上运行，结束后删掉。
record ProcessSpec {
    command: String
    args: List[String]
    copy_data: String
}

fn preview_io(target: json.Value, start: Bool, body: String) -> Exchange {
    return Exchange {
        credential: "",
        target: target,
        channel: "player",
        start: start,
        finish: false,
        write: body,
        read: true,
        headers: Map.new(),
    }
}

fn launch_spec(
    surface: Surface,
    bin: String,
    folder: String,
    state: String,
    storage: String,
    copy_data: String,
) -> Result[Exchange, String] {
    var args = ["--control"]
    if not state.is_empty() {
        args.push("--state")
        args.push(state)
    }
    if has_access(surface.permissions) {
        const extra = launch_flags(
            surface: surface,
            options: surface.permissions,
            storage: storage,
        )?
        for arg in extra {
            args.push(arg)
        }
    }
    for item in surface.images {
        if not safe_path(item.path) or not item.path.ends_with(".xs") {
            return err("无效的应用镜像路径。")
        }
        args.push("\{folder}/\{item.path}")
    }
    const spec = ProcessSpec { command: installed_host(bin)?, args: args, copy_data: copy_data }
    return ok(preview_io(target: json.to_value(spec), start: true, body: ""))
}

fn invoke_packet(surface: Surface, name: String, args: json.Value) -> Result[Exchange, String] {
    const body = tool_packet(id: 9, map: surface.methods, name: name, args: args)?
    return ok(preview_io(target: as_json("{}"), start: false, body: body))
}

fn tool_packet(
    id: I64,
    map: Map[String, List[String]],
    name: String,
    args: json.Value,
) -> Result[String, String] {
    var selected = ""
    var method = ""
    for owner in map.keys() {
        const short = owner.split(".").last().unwrap_or("")
        for item in map.get(owner).unwrap_or([]) {
            if name == item or name == "\{short}.\{item}" or name == "\{owner}.\{item}" {
                if not selected.is_empty() {
                    return err("请用线名和工具名指定要调用的工具。")
                }
                set selected = owner
                set method = item
            }
        }
    }
    if selected.is_empty() {
        return err("没有这个应用工具。\{name}")
    }
    return ok(
        "{\"id\":\{id},\"op\":\"call\",\"limit_ms\":30000,\"strand\":\{json.encode(selected)},\"tool\":\{json.encode(method)},\"args\":\{json.encode(args)}}",
    )
}

fn screen_reply(body: String) -> Panel {
    return Panel { meter: "", message: "", image: "", review: false, io: "", screen: body }
}

fn display_page(surface: Surface, info: String) -> Panel {
    return Panel {
        meter: "",
        message: info,
        image: "",
        review: false,
        io: "",
        screen: json.encode(surface),
    }
}

// 交付出的软件在自己的窗口里打开，不占用智能体的小窗。notice 表示有话要让用户看到。
// start 是打开它的那条启动指令，程序自己停了以后宿主照原样再用。
fn stage_page(surface: Surface, info: String, notice: Bool, start: Option[Exchange]) -> Panel {
    var panel = display_page(surface: surface, info: info)
    match as_json(panel.screen) {
        object(fields) => {
            var page = fields
            page.insert(key: "stage", value: json.to_value(true))
            match start {
                some(op) => {
                    page.insert(key: "start", value: json.to_value(json.encode(op)))
                    const names = surface.images.map(|image| image.name)
                    page.insert(key: "strands", value: json.to_value(names))
                }
                none => {}
            }
            if notice {
                page.insert(key: "notice", value: json.to_value(true))
            }
            set panel.screen = json.encode(json.Value.object(page))
        }
        _ => {}
    }
    return panel
}

// 只在独立的试运行页面执行操作。发行包不包含试用脚本。
fn exercise(surface: Surface, call: Action) -> Panel {
    var pages = surface.pages
    const code = field(v: call.args, key: "code")
    if call.name == "try_ui" {
        pages.insert(
            key: "__exercise.js",
            value: "window.__exercise = async function (ui) {\n\{code}\n}",
        )
    }
    const dark = json.get[Bool](value: call.args, path: "$.dark").unwrap_or(false)
    return screen_reply(
        "{\"look\":\{json.encode(surface.look)},\"pages\":\{json.encode(pages)},\"check\":\{json.encode(call.name)},\"dark\":\{dark}}",
    )
}

fn picture_message(png: String, anthropic: Bool) -> json.Value {
    return typed_picture(data: png, mime: "image/png", anthropic: anthropic)
}

fn typed_picture(data: String, mime: String, anthropic: Bool) -> json.Value {
    if anthropic {
        return as_json(
            "{\"type\":\"image\",\"source\":{\"type\":\"base64\",\"media_type\":\{json.encode(mime)},\"data\":\{json.encode(data)}}}",
        )
    }
    const url = "data:\{mime};base64,\{data}"
    return as_json("{\"type\":\"image_url\",\"image_url\":{\"url\":\{json.encode(url)}}}")
}

fn resources(options: json.Value, name: String) -> List[json.Value] {
    return json.get[List[json.Value]](value: options, path: "$.\{name}").unwrap_or([])
}

fn has_access(options: json.Value) -> Bool {
    return [
        "network",
        "programs",
        "folders",
        "background",
        "keys",
        "files",
    ].any(|name| not resources(options: options, name: name).is_empty())
}

fn owner_of(surface: Surface, item: json.Value) -> Result[String, String] {
    const name = field(v: item, key: "strand")
    if name.is_empty() and surface.images.len() == 1 {
        return ok(surface.images[0].name)
    }
    if name.is_empty() or not surface.images.any(|entry| entry.name == name) {
        return err("请写明权限属于哪根线。")
    }
    return ok(name)
}

fn launch_flags(
    surface: Surface,
    options: json.Value,
    storage: String,
) -> Result[List[String], String] {
    var flags = ["--key-group", "xapp-\{surface.name}"]
    for address in json.get[List[String]](value: options, path: "$.network").unwrap_or([]) {
        if address.is_empty() or address.contains(
            "*",
        ) or address.starts_with("-") or not address.contains(":") {
            return err("只允许具体的主机和端口。")
        }
        flags.push("--allow-net")
        flags.push(address)
    }
    for item in resources(options: options, name: "keys") {
        const key = field(v: item, key: "name")
        const owner = owner_of(surface: surface, item: item)?
        if not simple_name(key) {
            return err("凭据名无效。")
        }
        flags.push("--allow-key")
        flags.push("\{owner}=\{key}")
    }
    for item in resources(options: options, name: "background") {
        const owner = owner_of(surface: surface, item: item)?
        const name = field(v: item, key: "tool")
        if not simple_name(name) {
            return err("常驻工具名无效。")
        }
        for i in 0..surface.images.len() {
            if surface.images[i].name == owner {
                flags.push("--keep-tool")
                flags.push("\{i + 1}.\{name}")
            }
        }
    }
    var bound: List[String] = []
    for file in resources(options: options, name: "files") {
        const key = field(v: file, key: "need")
        const owner = owner_of(surface: surface, item: file)?
        if not simple_name(key) {
            return err("样例依赖名无效。")
        }
        const pair = "\{owner}.\{key}"
        if not bound.contains(pair) {
            flags.push("--allow-write")
            flags.push("\{pair}=\{storage}/\{key}")
            bound.push(pair)
        }
    }
    for group in ["folders", "programs"] {
        for item in resources(options: options, name: group) {
            const key = field(v: item, key: "need")
            const owner = owner_of(surface: surface, item: item)?
            if not simple_name(key) {
                return err("请写明应用依赖名 need。")
            }
            var path = local_path(field(v: item, key: "path"))
            if group == "programs" {
                set path = local_path(field(v: item, key: "program"))
                if not allowed_program(path) {
                    return err("请使用普通程序的 EXE 完整路径，不可指定命令行或其他语言工具。")
                }
                flags.push("--allow-program")
            } else {
                if not file_ok(path) {
                    return err("文件夹路径无效。")
                }
                if json.get[Bool](value: item, path: "$.write").unwrap_or(false) {
                    flags.push("--allow-write")
                } else {
                    flags.push("--allow-read")
                }
            }
            flags.push("\{owner}.\{key}=\{path}")
        }
    }
    return ok(flags)
}

fn page_document(generation: I64, separate: Bool) -> web.Document {
    var id: I64 = 1
    if separate {
        set id = generation + 1
    }
    return web.Document { id: window.WindowId(id), generation: generation }
}

fn page_error(doc: web.Document, ticket: I64, why: String) -> Panel {
    return screen_reply(
        "{\"document\":\{json.encode(doc)},\"pageTicket\":\{ticket},\"error\":\{json.encode(why)}}",
    )
}

// 仅交付工具结果。应用数据不能成为桌面事件。
fn page_reply(doc: web.Document, ticket: I64, body: String) -> Panel {
    const packet = as_json(body)
    const reason = field(v: packet, key: "error")
    if not reason.is_empty() {
        return page_error(doc: doc, ticket: ticket, why: reason)
    }
    const result = json.get[json.Value](value: packet, path: "$.ok") else {
        return page_error(doc: doc, ticket: ticket, why: "没有收到应用工具结果。")
    }
    return screen_reply(
        "{\"document\":\{json.encode(doc)},\"pageTicket\":\{ticket},\"ok\":\{json.encode(result)}}",
    )
}

// 只把依赖名交给桌面适配层。每个键获得独立的临时只读空目录。
record TrialSpec {
    profile: String
    command: String
    args: List[String]
    empty_folders: List[String]
}

fn trial_folders(surface: Surface) -> Result[List[String], String] {
    var pairs: List[String] = []
    for group in ["files", "folders"] {
        for item in resources(options: surface.permissions, name: group) {
            const owner = owner_of(surface: surface, item: item)?
            const key = field(v: item, key: "need")
            if not simple_name(key) {
                return err("试启动的文件夹依赖名无效。")
            }
            const pair = "\{owner}.\{key}"
            if not pairs.contains(pair) {
                pairs.push(pair)
            }
        }
    }
    return ok(pairs)
}

// 试启动走独立控制管道。不带真实数据目录、凭据或常驻工具。
fn trial_io(target: json.Value, start: Bool, body: String, finish: Bool) -> Exchange {
    var op = preview_io(target: target, start: start, body: body)
    set op.channel = "trial"
    set op.finish = finish
    return op
}

fn check_trial_tools(value: json.Value, candidates: List[TrialImage]) -> Bool {
    const docs = json.get[List[json.Value]](value: value, path: "$.ok.strands") else {
        return false
    }
    var seen: List[String] = []
    for doc in docs {
        const name = field(v: doc, key: "strand")
        const methods = json.get[List[ToolInfo]](value: doc, path: "$.tools") else {
            return false
        }
        if seen.contains(name) or methods.is_empty() or not candidates.any(
            |item| item.name == name and item.tools == methods,
        ) {
            return false
        }
        seen.push(name)
    }
    // xhost 的 tools 回答不列没有工具的线，其激活事件仍须核对。
    return candidates.all(|item| seen.contains(item.name) or item.tools.is_empty())
}

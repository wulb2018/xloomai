use std.json
use std.project

record Surface {
    name: String
    pages: Map[String, String]
    images: List[project.Image]
    methods: Map[String, List[String]]
}

record ProcessSpec {
    command: String
    args: List[String]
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
) -> Result[Exchange, String] {
    var args = ["--control"]
    if not state.is_empty() {
        args.push("--state")
        args.push(state)
    }
    for item in surface.images {
        if not safe_path(item.path) or not item.path.ends_with(".xs") {
            return err("无效的应用镜像路径。")
        }
        args.push("\{folder}/\{item.path}")
    }
    const spec = ProcessSpec { command: "\{bin}/xhost.exe", args: args }
    return ok(preview_io(target: json.to_value(spec), start: true, body: ""))
}

fn invoke_packet(surface: Surface, name: String, args: json.Value) -> Result[Exchange, String] {
    var selected = ""
    var method = ""
    const map = surface.methods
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
    const body = "{\"id\":9,\"op\":\"call\",\"limit_ms\":30000,\"strand\":\{json.encode(selected)},\"tool\":\{json.encode(method)},\"args\":\{json.encode(args)}}"
    return ok(preview_io(target: as_json("{}"), start: false, body: body))
}

fn screen_reply(body: String) -> Panel {
    return Panel { message: "", image: "", review: false, io: "", screen: body }
}

fn display_page(surface: Surface, info: String) -> Panel {
    return Panel { message: info, image: "", review: false, io: "", screen: json.encode(surface) }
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
        "{\"pages\":\{json.encode(pages)},\"check\":\{json.encode(call.name)},\"dark\":\{dark}}",
    )
}

fn picture_message(png: String, anthropic: Bool) -> json.Value {
    if anthropic {
        return as_json(
            "{\"type\":\"image\",\"source\":{\"type\":\"base64\",\"media_type\":\"image/png\",\"data\":\{json.encode(png)}}}",
        )
    }
    return as_json(
        "{\"type\":\"image_url\",\"image_url\":{\"url\":\"data:image/png;base64,\{png}\"}}",
    )
}

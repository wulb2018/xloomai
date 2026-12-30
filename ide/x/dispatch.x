use std.json
use std.text
use std.net

// 工具参数、消息和外部结果始终走 JSON。工具名从模型协议提取，正文永不执行。
record Action {
    id: String
    name: String
    args: json.Value
}

record Dialogue {
    serial: I64
    plan: Bool
    body: String
    choices: List[String]
}

/// 编辑器针对当前提问或方案的回答。选项下标从零开始。
pub record DialogueReply {
    serial: I64
    action: String
    index: I64
    text: String
}

fn dialogue_panel(page: Dialogue) -> Panel {
    var note = text.join(parts: page.choices, sep: " · ")
    if page.plan {
        set note = "/确认 照此执行，输入意见修改方案，或 /取消。"
    } else {
        set note = "\{note}\n输入你的回答，或 /取消。"
    }
    var result = say("\{page.body}\n\{note}")
    set result.review = page.plan
    set result.screen = "{\"dialogue\":\{json.encode(page)}}"
    return result
}

record Step {
    reply: String
    calls: List[Action]
    wire: json.Value
    tokens: I64
}

fn field(v: json.Value, key: String) -> String {
    return json.get[String](value: v, path: "$.\{key}").unwrap_or("")
}

fn number(v: json.Value, key: String) -> I64 {
    return json.get[I64](value: v, path: "$.\{key}").unwrap_or(0)
}

fn object_of(v: json.Value, key: String) -> json.Value {
    return json.get[json.Value](value: v, path: "$.\{key}").unwrap_or(json.Value.null)
}

fn simple_name(name: String) -> Bool {
    return not name.is_empty() and name.len() <= 100 and name.chars().all(
        |c| (
            c >= 'a'
            and c <= 'z'
        ) or (
            c >= 'A'
            and c <= 'Z'
        ) or (c >= '0' and c <= '9') or c == '_' or c == '-' or (c >= '一' and c <= '龥'),
    )
}

fn clipped(s: String, limit: I64) -> String {
    if s.len() <= limit or s.chars().len() <= limit {
        return s
    }
    return "\{text.slice(s: s, start: 0, end: limit)}\n…（已截短）"
}

fn as_json(s: String) -> json.Value {
    return json.parse(s).unwrap_or(json.Value.null)
}

// 工具参数可省略。显式 null、数组等不能作为空对象交给应用或连接器。
fn tool_object(input: json.Value) -> Result[json.Value, String] {
    const fields = json.get[Map[String, json.Value]](value: input, path: "$") else {
        return err("工具输入必须是 JSON 对象。")
    }
    return match fields.get("args").unwrap_or(as_json("{}")) {
        object(values) => ok(json.Value.object(values))
        _ => err("工具参数 args 必须是 JSON 对象。")
    }
}

// 两种模型协议使用同一套对象说明。嵌套项也沿用字段名、类型与可省略标记。
fn input_schema(fields: String) -> String {
    var props: Map[String, json.Value] = Map.new()
    var required: List[String] = []
    for item in fields.split(" ") {
        if item.is_empty() {
            continue
        }
        const pair = text.replace(s: item, old: "?", new: "").split(":")
        if not item.ends_with("?") {
            required.push(pair[0])
        }
        const kind = pair.get(1).unwrap_or("string")
        const members = match kind {
            "tasks" => "title task writes:boolean?"
            "steps" => "text done:boolean?"
            "keys" => "name host why strand?"
            "background" => "strand tool"
            "programs" => "need program why strand?"
            "files" => "need path text strand?"
            "folders" => "need path write:boolean? strand?"
            _ => ""
        }
        var spec = "{\"type\":\{json.encode(kind)}}"
        if not members.is_empty() {
            var bounds = ""
            if kind == "tasks" or kind == "steps" {
                const limit = match kind {
                    "tasks" => 6
                    _ => 12
                }
                set bounds = ",\"minItems\":1,\"maxItems\":\{limit}"
            }
            set spec = "{\"type\":\"array\",\"items\":\{input_schema(members)}\{bounds}}"
        } else if kind == "array" {
            set spec = "{\"type\":\"array\",\"items\":{\"type\":\"string\"}}"
        } else if kind == "wait" {
            set spec = "{\"type\":\"integer\",\"minimum\":0,\"maximum\":600}"
        } else if kind.contains(",") {
            const choices = kind.split(",")
            set spec = "{\"type\":\"string\",\"enum\":\{json.encode(choices)}}"
        }
        props.insert(key: pair[0], value: as_json(spec))
    }
    return "{\"type\":\"object\",\"properties\":\{json.encode(props)},\"required\":\{json.encode(required)},\"additionalProperties\":false}"
}

fn tool_catalog(anthropic: Bool, allowed: List[String]) -> String {
    const definitions =
        \\helpers|并行分派 1 至 6 个独立任务，分别写明 title、完整任务 task，修改项目用 writes=true。帮手可多轮调用受限工具，不共享对话，不能改同一文件|tasks:tasks
        \\schedule|定时任务 add list remove。只在用户要求后添加|action:add,list,remove task? after_minutes:integer? every_minutes:integer? daily_at? id:integer?
        \\plan|列出当前进度，每步 text、done|steps:steps
        \\propose_plan|请用户批准计划|text
        \\ask_user|向用户提问|question choices:array?
        \\remember|记住用户偏好或移除含该字样的记忆|add? remove?
        \\read_manual|读 X 手册 apps network stdlib strands files testing diagnostics|name:apps,network,files,stdlib,strands,testing,diagnostics
        \\use_skill|读取技能或技能目录中的参考文件|name file?
        \\save_skill|保存技能|name about text
        \\connectors|MCP 服务 list 列出，tools 列工具，add 添加，remove 移除。headers 和 env 中的凭据写占位符 ${key}，用户用 /凭据 名称 保存，禁止明文|action:list,tools,add,remove name? command? args:array? url? headers:object? env:object? why?
        \\use_connector|调用一个 MCP 工具|name tool args:object? why
        \\open_app|打开应用，新建时 create 为 true|name create:boolean?
        \\list_folder|列出用户指定的文件夹，完整路径|path
        \\search_folder|在指定的普通文件夹内搜索文本或文件名|path text
        \\read_computer_file|读取普通文本、小型 PNG、JPEG 或 PDF，页码如 3-5，picture 为 true 时读 PDF 页面图|path pages? picture:boolean?
        \\change_file|更改文档 write folder move bin，覆盖前备份到 X-Recovery，bin 送入系统回收站|action:write,folder,move,bin path content? to?
        \\command|运行获准的 Windows 命令。wait_seconds 为零时在后台运行。禁止运行其他语言的脚本|command why folder? wait_seconds:wait?
        \\command_output|查看后台进程的新输出或停止进程|id:integer wait_seconds:wait? stop:boolean?
        \\run_program|运行用户选定的程序，program 和指定的 folder 用完整路径。省略 folder 时使用空临时目录|program args:array? folder? why
        \\search_web|搜索公开网页|words
        \\read_web|读取公开网页|url
        \\list_files|列出应用的文件|
        \\read_file|读一个源文件|path
        \\search_files|查找含有原文的代码行|text
        \\find_code|查询 X 符号的 definition references implementations about 或 outline|action:definition,references,implementations,about,outline path line:integer? name?
        \\write_file|写整个文件|path content
        \\edit_file|替换唯一一处匹配|path old new
        \\delete_file|删除一个源文件|path
        \\test|运行 X 测试|
        \\check|检查代码|
        \\run|隔离试运行，用应用现有数据的副本，不写回。权限须用户确认。network 为主机:端口。各项写 strand，folders 写 need path write，files 写 need path text 做样例，programs 写 need program why，keys 写 name host why，background 写 tool。|network:array? keys:keys? background:background? programs:programs? files:files? folders:folders?
        \\call_tool|调用试运行的应用工具|strand tool args:object?
        \\look|查看试运行页面的截图|dark:boolean?
        \\try_ui|试用页面。代码中可写 await ui.click(文字或选择器)，await ui.type(选择器,文字)，await ui.key("Enter")，await ui.wait(毫秒)，return ui.text()|code
        \\app_log|查看试运行的输出|
        \\versions|列出已保存版本|
        \\restore_version|恢复一个历史版本|version:integer
        \\deliver|先成功运行、look 和 try_ui。导出并打开软件、保存版本，这轮随之结束。said 告诉用户做好了什么、怎么用|said
    var tools: List[String] = []
    for row in text.lines(definitions) {
        const parts = row.split("|")
        if parts.len() < 3 or (not allowed.is_empty() and not allowed.contains(parts[0])) {
            continue
        }
        const params = input_schema(parts[2])
        const meta = "\"name\":\{json.encode(parts[0])},\"description\":\{json.encode(parts[1])}"
        if anthropic {
            tools.push("{\{meta},\"input_schema\":\{params}}")
        } else {
            tools.push("{\"type\":\"function\",\"function\":{\{meta},\"parameters\":\{params}}}")
        }
    }
    const all = text.join(parts: tools, sep: ",")
    return "[\{all}]"
}

// none 为主控的完整工具表，some 只包含明确列出的工具，空清单用于纯文字请求。
fn prompt(
    link: Connection,
    model: String,
    instructions: String,
    turns: List[json.Value],
    allowed: Option[List[String]],
) -> Result[net.Request, String] {
    var messages = turns
    var extra = ""
    const stream = allowed == none
    const limits = model_limits(provider: link.id, model: model, saved: link.limits)?
    if link.anthropic {
        set extra = ",\"system\":\{json.encode(instructions)}"
        if not link.effort.is_empty() {
            set extra = "\{extra},\"output_config\":\{json.encode(Reasoning { effort: link.effort })}"
        }
    } else {
        var guidance = instructions
        if limits.thinking > 0 {
            set extra = ",\"thinking_budget\":\{limits.thinking}"
        }
        if stream and limits.thinking > 0 {
            set guidance = "\{instructions}\n生成应用时先实现最小能运行的版本。较长的实现拆分为多个小模块，每轮只写一个完整文件，必要时用 edit_file 分步补充。不要在回答中重复输出工具里的代码。"
        }
        set messages = [json.to_value(Message { role: "system", content: guidance })]
        for turn in turns {
            messages.push(turn)
        }
    }
    if allowed != some([]) {
        const tools = tool_catalog(anthropic: link.anthropic, allowed: allowed.unwrap_or([]))
        set extra = ",\"tools\":\{tools}\{extra}"
    }
    if stream and not link.anthropic {
        set extra = "\{extra},\"stream_options\":{\"include_usage\":true}"
    }
    const body = "{\"model\":\{json.encode(model)},\"max_tokens\":\{limits.output},\"stream\":\{json.encode(stream)},\"messages\":\{json.encode(messages)}\{extra}}"
    // 主对话先组装完整请求再决定是否整理；纯文字摘要和帮手不得递归整理。
    if not stream {
        limits.check_input(estimate_tokens(body.len()))?
    }
    return authorized(link: link, body: body)
}

fn understand(response: net.Response, anthropic: Bool) -> Result[Step, String] {
    if not response.is_ok() {
        if response.status == 400 {
            return err("模型服务返回 HTTP 400。请检查接口、模型和工具调用支持。有的模型输出上限较低，可在模型设置中调小最大输出。")
        }
        return err("模型服务返回 HTTP \{response.status}。请检查接口、模型和工具调用支持。")
    }
    const v = json.parse(response.text()) else {
        return err("模型服务没有返回 JSON。")
    }
    var calls: List[Action] = []
    var reply = ""
    var wire = object_of(v: v, key: "choices[0].message")
    var tokens = number(v: v, key: "usage.total_tokens")
    if anthropic {
        const blocks = json.get[List[json.Value]](value: v, path: "$.content") else {
            return err("模型没有返回内容块。")
        }
        set wire = as_json("{\"role\":\"assistant\",\"content\":\{json.encode(blocks)}}")
        set tokens = number(v: v, key: "usage.input_tokens") + number(
            v: v,
            key: "usage.output_tokens",
        ) + number(
            v: v,
            key: "usage.cache_read_input_tokens",
        ) + number(
            v: v,
            key: "usage.cache_creation_input_tokens",
        )
        for b in blocks {
            const kind = field(v: b, key: "type")
            if kind == "text" {
                const body = field(v: b, key: "text")
                set reply = "\{reply}\{body}"
            } else if kind == "tool_use" {
                calls.push(
                    Action {
                        id: field(v: b, key: "id"),
                        name: field(v: b, key: "name"),
                        args: object_of(v: b, key: "input"),
                    },
                )
            }
        }
    } else {
        set reply = field(v: wire, key: "content")
        const items = json.get[List[json.Value]](value: wire, path: "$.tool_calls").unwrap_or([])
        for item in items {
            const args = json.parse(field(v: item, key: "function.arguments")) else {
                return err("工具参数不是 JSON，未执行。")
            }
            calls.push(
                Action {
                    id: field(v: item, key: "id"),
                    name: field(v: item, key: "function.name"),
                    args: args,
                },
            )
        }
    }
    if calls.len() > 24 or calls.any(|c| c.id.is_empty() or c.name.is_empty()) {
        return err("无效的工具调用，未执行。")
    }
    if calls.is_empty() and reply.trim().is_empty() {
        return err("模型没有返回正文或工具调用。")
    }
    return ok(Step { reply: reply, calls: calls, wire: wire, tokens: tokens })
}

fn tool_reply(id: String, output: String, anthropic: Bool) -> json.Value {
    const data = json.encode(clipped(s: output, limit: 24000))
    if anthropic {
        return as_json(
            "{\"type\":\"tool_result\",\"tool_use_id\":\{json.encode(id)},\"content\":\{data}}",
        )
    }
    return as_json("{\"role\":\"tool\",\"tool_call_id\":\{json.encode(id)},\"content\":\{data}}")
}

// 摘要不能进入行动队列。即使服务主动附上工具，也不接受这次摘要。
fn summary_text(response: net.Response, anthropic: Bool) -> Result[Step, String] {
    const step = understand(response: response, anthropic: anthropic)?
    if not step.calls.is_empty() {
        return err("摘要包含工具请求，未执行。")
    }
    const data = as_json(response.text())
    if anthropic {
        const stop = field(v: data, key: "stop_reason")
        const blocks = json.get[List[json.Value]](value: data, path: "$.content").unwrap_or([])
        if not ["", "end_turn", "stop_sequence"].contains(stop) or blocks.any(
            |b| not ["text", "thinking", "redacted_thinking"].contains(field(v: b, key: "type")),
        ) {
            return err("摘要未完整返回或含有其他操作。")
        }
    } else {
        const stop = field(v: data, key: "choices[0].finish_reason")
        if not ["", "stop"].contains(stop) or json.get[json.Value](
            value: step.wire,
            path: "$.function_call.name",
        ).is_ok() or not field(v: step.wire, key: "refusal").is_empty() {
            return err("摘要未完整返回或含有其他操作。")
        }
    }
    return ok(step)
}

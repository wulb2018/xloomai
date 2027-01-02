use std.json
use std.net
use std.text

// 模型只能返回两个文件的内容。文件名、包清单、工具调用都由 IDE 决定。
record Code {
    source: String
    tests: String
}

record Message {
    role: String
    content: String
}

record Question {
    model: String
    messages: List[Message]
    max_tokens: I64
    stream: Bool
}

record Reasoning {
    effort: String
}

record DeepQuestion {
    model: String
    messages: List[Message]
    max_tokens: I64
    stream: Bool
    output_config: Reasoning
}

/// 用户保存的接口。宿主只给本次选择的目标发放权限。
pub record Connection {
    id: String
    url: String
    anthropic: Bool
    keyed: Bool
    effort: String
    limits: Option[Limits]
}

/// 可接收录音的预设服务及其时长上限。
pub record Listener {
    id: String
    models: List[String]
    seconds: I64
    chat: Bool
}

record Task {
    request: String
    current: Code
    diagnostics: String
}

/// 可选厂商。窗口和请求使用同一份地址，模型不能指定地址。
pub record Service {
    /// 凭据名。
    id: String
    /// 用户看到的名字。
    name: String
    /// 请求的完整地址。
    url: String
    /// 是否使用 messages 协议。
    anthropic: Bool
    /// 是否需要已绑定的凭据。
    keyed: Bool
}

fn services() -> List[Service] {
    return [
        Service {
            id: "ollama",
            name: "Ollama · 本机",
            url: "http://127.0.0.1:11434/v1/chat/completions",
            anthropic: false,
            keyed: false,
        },
        Service {
            id: "deepseek",
            name: "DeepSeek",
            url: "https://api.deepseek.com/chat/completions",
            anthropic: false,
            keyed: true,
        },
        Service {
            id: "minimax",
            name: "MiniMax",
            url: "https://api.minimax.cn/v1/chat/completions",
            anthropic: false,
            keyed: true,
        },
        Service {
            id: "openai",
            name: "OpenAI",
            url: "https://api.openai.com/v1/chat/completions",
            anthropic: false,
            keyed: true,
        },
        Service {
            id: "anthropic",
            name: "Claude",
            url: "https://api.anthropic.com/v1/messages",
            anthropic: true,
            keyed: true,
        },
        Service {
            id: "zhipu",
            name: "智谱",
            url: "https://open.bigmodel.cn/api/paas/v4/chat/completions",
            anthropic: false,
            keyed: true,
        },
        Service {
            id: "kimi",
            name: "Kimi",
            url: "https://api.moonshot.cn/v1/chat/completions",
            anthropic: false,
            keyed: true,
        },
        Service {
            id: "aliyun",
            name: "阿里云百炼",
            url: "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions",
            anthropic: false,
            keyed: true,
        },
        Service {
            id: "volcano",
            name: "火山方舟",
            url: "https://ark.cn-beijing.volces.com/api/v3/chat/completions",
            anthropic: false,
            keyed: true,
        },
        Service {
            id: "siliconflow",
            name: "硅基流动",
            url: "https://api.siliconflow.cn/v1/chat/completions",
            anthropic: false,
            keyed: true,
        },
        Service {
            id: "openrouter",
            name: "OpenRouter",
            url: "https://openrouter.ai/api/v1/chat/completions",
            anthropic: false,
            keyed: true,
        },
        Service {
            id: "groq",
            name: "Groq",
            url: "https://api.groq.com/openai/v1/chat/completions",
            anthropic: false,
            keyed: true,
        },
    ]
}

/// 窗口选择的模型。磁盘上只保存模型名，不含凭据。
pub record Profiles {
    selected: String
    profiles: Map[String, List[String]]
}

/// 设置线描述传输格式。操作系统适配层核对目标、填入音频字节和凭据。
pub record AttachmentPlan {
    media: String
    field: String
    filename: String
    text_field: String
}

record ProbePlan {
    limit_ms: I64
    silence_ms: I64
}

/// 仅传递格式，不向设置线交付原始附件。
pub record SettingsRequest {
    url: String
    format: String
    body: String
    /// 仅含公开版本信息和 std.net 凭据占位符。宿主核对同源和凭据名后发送。
    headers: List[net.Header]
    attachment: Option[AttachmentPlan]
    audio_pointer: String
    read_as: String
}

fn base_address(url: String) -> String {
    const chars = url.trim().chars()
    var end = chars.len()
    while end > 0 and chars[end - 1] == '/' {
        set end = end - 1
    }
    const base = text.from_chars(chars.take(end))
    for suffix in ["/chat/completions", "/audio/transcriptions", "/models", "/messages"] {
        if base.ends_with(suffix) {
            return text.from_chars(chars.take(end - suffix.chars().len()))
        }
    }
    return base
}

fn voice_catalog() -> List[Listener] {
    return [
        Listener { id: "zhipu", models: ["glm-asr-2512"], seconds: 30, chat: false },
        Listener { id: "aliyun", models: ["qwen3-asr-flash"], seconds: 230, chat: true },
        Listener {
            id: "siliconflow",
            models: ["FunAudioLLM/SenseVoiceSmall", "TeleAI/TeleSpeechASR"],
            seconds: 300,
            chat: false,
        },
        Listener {
            id: "openai",
            models: ["gpt-4o-mini-transcribe", "gpt-4o-transcribe", "whisper-1"],
            seconds: 300,
            chat: false,
        },
        Listener {
            id: "groq",
            models: ["whisper-large-v3-turbo", "whisper-large-v3"],
            seconds: 300,
            chat: false,
        },
    ]
}

/// 经过设置线核对的非秘密选项。录音秒数和转写方式来自内置清单。
pub record ModelPolicy {
    model: String
    seconds: I64
    chat_audio: Bool
    remember_effort: Bool
    effort: String
}

/// 按语音与聊天分开验证；列模型时允许空模型名。
fn model_policy(
    provider: String,
    model: String,
    voice: Bool,
    anthropic: Bool,
    effort: String,
    listing: Bool,
) -> Result[ModelPolicy, String] {
    const custom = provider.starts_with("custom-") and provider.len() > 7
    if not custom and not services().any(|s| s.id == provider) {
        return err("请选择列表中的厂商。")
    }
    const name = model.trim()
    if not listing and (name.is_empty() or name.len() > 256) {
        return err("请填写有效的模型名。")
    }
    var result = ModelPolicy {
        model: name,
        seconds: 300,
        chat_audio: false,
        remember_effort: false,
        effort: "",
    }
    if voice {
        if anthropic {
            return err("该厂商没有语音接口。")
        }
        if custom {
            return ok(result)
        }
        for item in voice_catalog() {
            if item.id == provider {
                set result.seconds = item.seconds
                set result.chat_audio = item.chat
                return ok(result)
            }
        }
        return err("该厂商没有语音接口。")
    }
    if anthropic {
        if not ["", "low", "medium", "high", "xhigh", "max"].contains(effort) {
            return err("请选择思考深度。")
        }
        set result.remember_effort = true
        set result.effort = effort
    }
    return ok(result)
}

// 两条运行路径共享同一个宿主终态约定。错误与 ok 不能共存。
fn classify_replace(value: json.Value, expected: I64) -> String {
    if number(v: value, key: "id") != expected {
        return "unknown"
    }
    const ack = json.get[json.Value](value: value, path: "$.ok")
    if json.get[json.Value](value: value, path: "$.error").is_ok() {
        const reason = field(v: value, key: "error")
        if ack.is_ok() or reason.is_empty() {
            return "unknown"
        }
        if field(v: value, key: "code") == "not_saved" {
            return "unsaved"
        }
        return "rejected"
    }
    if ack.is_ok() and ack.unwrap_or(json.Value.null) == json.Value.null {
        return "applied"
    }
    return "unknown"
}

// 已由宿主解析服务地址。只传显式白名单字段，凭据只传本次是否要更新。
record ModelDraft {
    operation: String
    service: Option[Service]
    creating: Bool
    voice: Bool
    model: String
    pause: I64
    effort: String
    limits: Option[Limits]
    listing: Bool
    replaces_key: Bool
    current_chat: String
}

// 同 controller.Change 的具名载荷。试用不会生成变更。
choice ProfileChange {
    choose(
        voice: Bool,
        provider: String,
        model: String,
        pause: I64,
        custom: Option[Service],
        effort: Option[String],
        limits: Option[Limits],
    )
    remove(voice: Bool, provider: String, model: String)
    forget(provider: String)
}

record ModelEdit {
    change: Option[ProfileChange]
    policy: Option[ModelPolicy]
    restart: Bool
}

fn plan_edit(request: ModelDraft) -> Result[ModelEdit, String] {
    var edit = ModelEdit { change: none, policy: none, restart: false }
    const saving = request.operation == "save"
    const probe = request.operation == "probe"
    if not saving and not probe {
        const service = request.service else {
            return err("请先选择厂商。")
        }
        if request.creating or service.id.is_empty() {
            return err("未知的厂商。")
        }
        if request.operation == "forget" {
            set edit.change = some(ProfileChange.forget(provider: service.id))
        } else if request.operation == "removeModel" and not request.model.is_empty() {
            set edit.change = some(
                ProfileChange.remove(
                    voice: request.voice,
                    provider: service.id,
                    model: request.model,
                ),
            )
        } else {
            return err("模型操作无效。")
        }
        return ok(edit)
    }
    if request.limits.is_some() and (request.voice or not request.service.is_some()) {
        return err("仅在线大模型可设置上下文。")
    }
    if request.voice and not [0, 3, 5, 8].contains(request.pause) {
        return err("请选择停顿时长。")
    }
    const vendor = request.service else {
        if probe or request.creating {
            return err("请先选择厂商。")
        }
        set edit.change = some(
            ProfileChange.choose(
                voice: request.voice,
                provider: "",
                model: "",
                pause: request.pause,
                custom: none,
                effort: none,
                limits: none,
            ),
        )
        return ok(edit)
    }
    if request.creating and not vendor.id.starts_with("custom-") {
        return err("自定义厂商编号无效。")
    }
    const policy = model_policy(
        provider: vendor.id,
        model: request.model,
        voice: request.voice,
        anthropic: vendor.anthropic,
        effort: request.effort,
        listing: probe and request.listing,
    )?
    if request.limits.is_some() and not request.listing {
        model_limits(provider: vendor.id, model: policy.model, saved: request.limits)?
    }
    set edit.policy = some(policy)
    if saving {
        var extra: Option[Service] = none
        var effort: Option[String] = none
        if request.creating {
            set extra = some(vendor)
        }
        if policy.remember_effort {
            set effort = some(policy.effort)
        }
        set edit.restart = request.replaces_key and vendor.keyed and request.current_chat == vendor.id
        set edit.change = some(
            ProfileChange.choose(
                voice: request.voice,
                provider: vendor.id,
                model: policy.model,
                pause: request.pause,
                custom: extra,
                effort: effort,
                limits: request.limits,
            ),
        )
    }
    return ok(edit)
}

// 操作和凭据动作分开。只有保存可写入，只有忘记厂商可移除。
// 试用只返回当次请求策略，不能携带配置变更。
choice KeyAction {
    untouched
    verify_binding
    replace(restart: Bool)
    erase
}

choice ModelAction {
    probe(policy: ModelPolicy, listing: Bool, voice: Bool)
    publish(change: ProfileChange, key: KeyAction)
}

fn model_action(request: ModelDraft) -> Result[ModelAction, String] {
    const edit = plan_edit(request)?
    var key = KeyAction.untouched
    if request.operation == "probe" or request.operation == "save" {
        match request.service {
            some(service) => {
                if request.creating and service.keyed and not request.replaces_key {
                    return err("请填写新厂商的 API key。")
                }
                if request.replaces_key and not service.keyed {
                    return err("该服务未启用凭据，请清空 API key。")
                }
                if request.operation == "probe" {
                    const policy = edit.policy else {
                        return err("没有可用的试用方案。")
                    }
                    return ok(
                        ModelAction.probe(
                            policy: policy,
                            listing: request.listing,
                            voice: request.voice,
                        ),
                    )
                }
                if request.replaces_key {
                    set key = KeyAction.replace(restart: edit.restart)
                } else {
                    set key = KeyAction.verify_binding
                }
            }
            none => {
                if request.replaces_key {
                    return err("离线模式不保存凭据。")
                }
            }
        }
    } else if request.operation == "forget" {
        const service = request.service else {
            return err("请先选择厂商。")
        }
        if service.keyed {
            set key = KeyAction.erase
        }
    }
    const change = edit.change else {
        return err("没有可保存的设置。")
    }
    return ok(ModelAction.publish(change: change, key: key))
}

fn available_id(taken: List[String]) -> String {
    var used: Map[String, Bool] = Map.new()
    for name in taken {
        used.insert(key: name.lower(), value: true)
    }
    var n = 1
    while used.contains("custom-\{n}") {
        set n = n + 1
    }
    return "custom-\{n}"
}

fn service_endpoint(url: String, anthropic: Bool) -> String {
    const base = base_address(url)
    if anthropic {
        if base.ends_with("/v1") {
            return "\{base}/messages"
        }
        return "\{base}/v1/messages"
    }
    return "\{base}/chat/completions"
}

// 与 controller.Configuration.route 的输出一致。这里只接收非秘密的设置选择。
record Pick {
    provider: String
    model: String
}

record Route {
    chosen: Pick
    custom: Option[Service]
    effort: String
    limits: Option[Limits]
    voice: Bool
    pause: I64
}

record BoundService {
    service: Service
    policy: ModelPolicy
    link: Connection
}

fn bind_service(route: Route) -> Result[BoundService, String] {
    const id = route.chosen.provider
    var selected = route.custom
    if id.starts_with("custom-") {
        const custom = route.custom else {
            return err("缺少自定义厂商配置。")
        }
        if custom.id != id or custom.url.trim().is_empty() {
            return err("自定义厂商与设置不符。")
        }
    } else {
        if route.custom.is_some() {
            return err("内置厂商不能使用自定义配置。")
        }
        for service in services() {
            if service.id == id {
                set selected = some(service)
            }
        }
    }
    const vendor = selected else {
        return err("未知的厂商。")
    }
    const policy = model_policy(
        provider: id,
        model: route.chosen.model,
        voice: route.voice,
        anthropic: vendor.anthropic,
        effort: route.effort,
        listing: false,
    )?
    const link = Connection {
        id: id,
        url: vendor.url,
        anthropic: vendor.anthropic,
        keyed: vendor.keyed,
        effort: policy.effort,
        limits: route.limits,
    }
    return ok(BoundService { service: vendor, policy: policy, link: link })
}

// 本地窗口只接收固定的动作。提前把决定交给界面线程，长任务不会挡住退出。
record WindowPlan {
    commands: DesktopCommands
    menu: Map[String, String]
    bindings: Map[String, String]
    fallback: String
    startup: String
}

fn desktop_plan(tray: Bool, installed: Bool, resume: Bool) -> WindowPlan {
    var controls: Map[String, String] = Map.new()
    var bindings: Map[String, String] = Map.new()
    if installed {
        // 软件有自己的窗口，这个小窗附在它上面。怎么关都只是收起，关软件窗口才退出。
        controls.insert(key: "minimize", value: "收起")
        bindings.insert(key: "minimize", value: "tuck")
        bindings.insert(key: "close", value: "tuck")
        bindings.insert(key: "systemClose", value: "tuck")
    } else {
        controls.insert(key: "minimize", value: "最小化")
        if tray {
            controls.insert(key: "tray", value: "收进托盘")
            bindings.insert(key: "tray", value: "tray")
            bindings.insert(key: "trayClick", value: "restore")
        }
        controls.insert(key: "close", value: "退出")
        bindings.insert(key: "minimize", value: "minimize")
        bindings.insert(key: "close", value: "close")
        bindings.insert(key: "systemClose", value: "close")
    }
    bindings.insert(key: "viewEditor", value: "restore")
    bindings.insert(key: "viewFocus", value: "restore")
    bindings.insert(key: "viewClose", value: "close")
    var startup = "idle"
    if installed {
        set startup = "release"
    } else if resume {
        set startup = "resume"
    }
    return WindowPlan {
        commands: desktop_commands(),
        menu: controls,
        bindings: bindings,
        fallback: "minimize",
        startup: startup,
    }
}

/// 设置窗口和宿主都从这里取得允许的厂商和窗口菜单，不需要授予任何权限。
strand Settings @1 {
    /// 选择请求接收者以及探测和审批的去留。停止由本机直接执行。
    /// facts: 受信窗口核实的命令、版本、草稿和忙闲状态
    tool window_request(facts: WindowFacts) -> WindowDecision {
        return window_decision(facts)
    }

    /// 决定主控回执的唯一用途。先绑定页面，成功后才允许接管试运行实例。
    /// facts: 从内置主控回执提取的标志，不含业务数据
    tool window_reply(facts: PanelFacts) -> Result[PanelStep, String] {
        return panel_step(facts)
    }

    /// 用户正在用的软件调用自己的工具。只按打开时登记的清单选线，不交给智能体。
    /// serial: 宿主分配的调用号，不与换版等操作共用
    /// methods: 当前页面所属版本的工具清单
    /// payload: 页面给的工具名和参数，JSON 文本
    tool stage_call(
        serial: I64,
        methods: Map[String, List[String]],
        payload: String,
    ) -> Result[String, String] {
        if serial < 1000 or payload.bytes().len() > 1048576 {
            return err("应用调用无效。")
        }
        const request = json.decode[Map[String, json.Value]](payload) else {
            return err("应用需要工具名和参数对象。")
        }
        const name = field(v: json.Value.object(request), key: "name")
        if request.len() != 2 or name.is_empty() {
            return err("应用需要工具名和参数对象。")
        }
        const args = match request.get("args").unwrap_or(json.Value.null) {
            object(fields) => json.Value.object(fields)
            _ => {
                return err("应用工具参数必须是 JSON 对象。")
            }
        }
        return tool_packet(id: serial, map: methods, name: name, args: args)
    }

    /// 判断应用回执的去向。草稿须先由用户决定，软件自己报的错另行记下。
    /// facts: 宿主从回执提取的标志，不含应用数据
    tool stage_reply(facts: StageFacts) -> StageStep {
        return stage_step(facts)
    }

    /// 软件的程序自己停了以后，要不要重新启动，启动得怎样。
    /// facts: 宿主转述的次数和事件，不含应用数据
    tool stage_wake(facts: WakeFacts) -> WakeStep {
        return wake_step(facts)
    }

    /// 用户对应用草稿的决定。
    /// serial: 宿主分配的调用号
    /// ticket: 应用宿主给出的草稿号
    /// allow: 用户是否许可
    tool stage_choice(serial: I64, ticket: I64, allow: Bool) -> Result[String, String] {
        if serial < 1000 or ticket < 0 {
            return err("应用草稿编号无效。")
        }
        var decision = "discard"
        if allow {
            set decision = "approve"
        }
        return ok("{\"id\":\{serial},\"op\":\"\{decision}\",\"draft\":\{ticket}}")
    }

    /// 根据本机核实的调用与结果类型分派进度、终态和恢复动作。
    /// role: 当前进度、最终回答、已过期、事件、断开或未知
    /// outcome: 结果类别，不含正文、凭据和原始错误
    /// application: 是否来自文本应用
    tool turn_reply(role: String, outcome: String, application: Bool) -> TurnStep {
        return turn_step(role: role, outcome: outcome, application: application)
    }

    /// 根据本机安装目录选择启动文件。结果只描述位置，不授予执行或目录权限。
    /// bin: 宿主提供的受信安装目录
    tool installed_paths(bin: String) -> Result[Installation, String] {
        return installation(bin)
    }

    /// 私有宿主先核实全部九类，再按已确认的操作选择。不得发送给页面或模型。
    tool approval_sources() -> List[ApprovalSource] {
        return desktop_sources()
    }

    /// 本地授权记录的分类和顺序。首项也是旧页面省略分类时的默认项。
    tool approval_catalog() -> List[ApprovalCategory] {
        return desktop_sources().map(|item| item.category)
    }

    /// 只接受本窗口核实的匹配情况。目录票不得改作单次写入或单文件长期授权。
    /// elapsed_ms: 本窗口用单调时钟量出的经过时间，向上取整
    tool approval_stage(
        kind: String,
        exact: Bool,
        directory: Bool,
        once: Bool,
        elapsed_ms: I64,
    ) -> Option[ApprovalStage] {
        if elapsed_ms < 0 or elapsed_ms > 300000 or exact == directory {
            return none
        }
        if once {
            if exact and (kind == "create" or kind == "write") {
                return some(ApprovalStage.single)
            }
            return none
        }
        if directory {
            if approval_file(kind) {
                return some(ApprovalStage.directory)
            }
            return none
        }
        if approval_file(kind) or ["names", "program", "command", "connector"].contains(kind) {
            return some(ApprovalStage.exact)
        }
        return none
    }

    /// 在桌面选择短命令的接收者。不接收对话正文、附件路径和命令参数。
    /// head: 斜杠命令名，普通对话为空
    /// bare: 命令后没有参数
    /// all_items: 参数恰好是全部
    /// attached: 是否有附件
    /// started: 主控已启动
    /// dialogue: 独立回答当前主控提出的问题
    tool session_action(
        head: String,
        bare: Bool,
        all_items: Bool,
        attached: Bool,
        started: Bool,
        dialogue: Bool,
    ) -> SessionAction {
        return classify_session(
            head: head,
            bare: bare,
            all_items: all_items,
            attached: attached,
            started: started,
            dialogue: dialogue,
        )
    }

    /// 只接受受信编辑器提取的命令头和状态。不接收凭据、附件路径或聊天内容。
    /// reviewing: 独立监督者启动前正在等待专用确认
    tool desktop_input(
        head: String,
        bare: Bool,
        all_items: Bool,
        attached: Bool,
        started: Bool,
        dialogue: Bool,
        reviewing: Bool,
    ) -> Result[DesktopInput, String] {
        const route = classify_session(
            head: head,
            bare: bare,
            all_items: all_items,
            attached: attached,
            started: started,
            dialogue: dialogue,
        )
        if route == SessionAction.route_launch {
            return ok(DesktopInput.launch)
        }
        if route == SessionAction.route_timers {
            return ok(DesktopInput.timers)
        }
        if route == SessionAction.route_expired {
            return err("请在当前问题中单独回复。")
        }
        if reviewing and route == SessionAction.route_confirm {
            return err("常驻命令请使用专用确认按钮，请重新输入 /常驻。")
        }
        if [
            SessionAction.route_start,
            SessionAction.route_review,
            SessionAction.route_overview,
            SessionAction.route_resident,
        ].contains(route) {
            if attached {
                return err("常驻操作请勿附加文件。")
            }
            return ok(DesktopInput.supervise(route: route))
        }
        return ok(DesktopInput.turn(route: route, exits: needs_exits(route)))
    }

    /// 区分试用、选用和移除。只为实际保存生成配置变更。
    /// request: 不含密钥的设置草稿
    tool edit_model(request: ModelDraft) -> Result[ModelEdit, String] {
        return plan_edit(request)
    }

    /// 给受信桌面入口生成互斥的试用或发布计划。不会接收或保存密钥值。
    /// request: 已确认厂商身份的非秘密表单
    tool desktop_model(request: ModelDraft) -> Result[ModelAction, String] {
        return model_action(request)
    }

    /// 为新厂商分配编号并决定凭据模式。宿主仍需核实目的地址和原始输入一致。
    /// taken: 配置与凭据存储占用的厂商编号
    /// name: 显示名称
    /// url: 已通过宿主检查的服务地址
    /// anthropic: 是否使用 messages 协议
    /// local: 宿主核验的本机地址
    /// supplied: 是否输入新凭据
    tool custom_service(
        taken: List[String],
        name: String,
        url: String,
        anthropic: Bool,
        local: Bool,
        supplied: Bool,
    ) -> Result[Service, String] {
        const label = name.trim()
        if label.is_empty() or label.bytes().len() > 128 {
            return err("请填写厂商名。")
        }
        return ok(Service {
            id: available_id(taken),
            name: label,
            url: service_endpoint(url: url, anthropic: anthropic),
            anthropic: anthropic,
            keyed: not local or supplied,
        })
    }

    /// 从配置主控核对的选择生成聊天或听写参数，不授予网络和凭据权限。
    /// route: 受信设置主控的选择。没有选择时仍能执行本地命令。
    tool bind_model(route: Option[Route]) -> Result[BoundService, String] {
        const active = route else {
            return ok(
                BoundService {
                    service: Service { id: "", name: "", url: "", anthropic: false, keyed: false },
                    policy: ModelPolicy {
                        model: "",
                        seconds: 0,
                        chat_audio: false,
                        remember_effort: false,
                        effort: "",
                    },
                    link: Connection {
                        id: "",
                        url: "",
                        anthropic: false,
                        keyed: false,
                        effort: "",
                        limits: none,
                    },
                },
            )
        }
        return bind_service(active)
    }

    /// 选择桌面启动方式、系统事件和窗口命令。只允许受信的本机入口安装这张表。
    /// tray: 本机支持可靠的通知区域恢复
    /// installed: 启动的是交付出的软件，本窗口是附在软件窗口上的小窗
    /// resume: 请求打开上次的应用
    tool window_plan(tray: Bool, installed: Bool, resume: Bool) -> WindowPlan {
        return desktop_plan(tray: tray, installed: installed, resume: resume)
    }

    /// 为当前桌面选择可用的窗口操作。没有可靠的恢复入口时只提供最小化和退出。
    /// tray: 宿主能在通知区域重建时重新登记图标
    tool window_menu(tray: Bool) -> Map[String, String] {
        return desktop_plan(tray: tray, installed: false, resume: false).menu
    }

    var application_serial: I64 = 0
    var application_pending: Option[ApplicationOpening] = none
    var application_last: String = ""

    /// 每个窗口启动时只装入一次记录，旧记录不能覆盖本窗口刚确认的版本。
    /// image: 受信宿主从本窗口的 active.txt 读取的相对镜像名
    tool restore_application(image: String) -> Bool {
        hold {
            if application_serial == 0 {
                set application_serial = 1
                if application_image(image) {
                    set application_last = copy(image)
                }
            }
            return not application_last.is_empty()
        }
    }

    /// 首次打开使用独立宿主，已运行时只换版。每次尝试使用新编号。
    /// candidate: 主控刚构建的镜像，空选项表示重开最后确认的版本
    /// running: 受信窗口已有正在运行的实例
    tool begin_application(
        candidate: Option[String],
        running: Bool,
    ) -> Result[ApplicationOpening, String] {
        hold {
            if application_serial < 1 or application_serial >= 4294967295 {
                return err("应用编号不可用，请重新打开 IDE。")
            }
            const image = candidate.unwrap_or(application_last)
            if not application_image(image) {
                return err("没有有效的启动版本，请重新编译应用。")
            }
            // 宿主只在空闲时开始。Esc 已在本机停止前一宿主，不必等设置线回复。
            set application_serial = application_serial + 1
            var phase = "正在打开应用"
            var limit_ms: I64 = 14000
            if running {
                set phase = "正在换上新版本"
                set limit_ms = 60000
            }
            const attempt = ApplicationOpening {
                serial: application_serial,
                image: image,
                replacing: running,
                limit_ms: limit_ms,
                phase: phase,
            }
            set application_pending = copy(some(attempt))
            return ok(attempt)
        }
    }

    /// 首次启动需已激活且就绪。换版只消费一次对应编号的回执。
    /// serial: 由 begin_application 分配的编号
    /// started: 独立宿主已就绪
    /// packet: 换版回执，首次启动或丢失回执时传空串
    tool finish_application(
        serial: I64,
        started: Bool,
        packet: String,
    ) -> Result[ApplicationResult, String] {
        hold {
            const stale = "应用操作已过期。"
            const attempt = application_pending else {
                return err(stale)
            }
            if attempt.serial != serial {
                return err(stale)
            }
            set application_pending = none
            var warning = ""
            if attempt.replacing {
                const reply = as_json(packet)
                const status = classify_replace(value: reply, expected: serial)
                if started or status == "unknown" {
                    return ok(ApplicationResult.close_instance(
                        reason: "换版结果未确认，已关闭应用。请核对数据后再打开，勿直接重试。",
                    ))
                }
                if status == "rejected" {
                    return ok(ApplicationResult.keep_image(reason: field(v: reply, key: "error")))
                }
                if status == "unsaved" {
                    set warning = field(v: reply, key: "error")
                }
            } else if not started or not packet.is_empty() {
                return ok(ApplicationResult.close_instance(reason: "应用尚未就绪，未更改启动版本。"))
            }
            set application_last = copy(attempt.image)
            return ok(publish_image(image: attempt.image, warning: warning))
        }
    }

    /// 兼容旧窗口固定编号 3 的换版核对。新窗口使用 finish_application。
    /// packet: 当前应用宿主返回的控制消息
    tool replacement_status(packet: String) -> String {
        return classify_replace(value: as_json(packet), expected: 3)
    }

    /// 用文件状态决定可否写入，配置正文和系统密钥不进控制消息。
    /// damaged: 启动时读取到损坏的配置
    /// unchanged: 持有设置写锁后核对的原文件是否仍相同
    /// rebuild: 用户在恢复页明确要求备份并重建
    tool write_policy(damaged: Bool, unchanged: Bool, rebuild: Bool) -> Result[Bool, String] {
        if not unchanged {
            return err("另一个窗口已更改设置。请重新打开 IDE，再核对配置。")
        }
        if damaged and not rebuild {
            return err("当前设置文件无法读取，请先备份并重建。")
        }
        if rebuild and not damaged {
            return err("设置文件无需重建。")
        }
        return ok(damaged)
    }

    /// 找到既没有配置也不占用旧凭据的自定义厂商编号。
    /// taken: 已有配置及系统凭据的名称，不含凭据值
    tool custom_id(taken: List[String]) -> String {
        return available_id(taken)
    }

    /// 选择厂商时只放行其中一个地址。
    tool providers() -> List[Service] {
        return services()
    }

    /// 未保存模型时的建议值。真实可用性由当前服务及用户账号决定。
    tool suggestions() -> Map[String, List[String]] {
        var presets: Map[String, List[String]] = Map.new()
        presets.insert(
            key: "minimax",
            value: ["MiniMax-M4", "MiniMax-M4-Highspeed", "MiniMax-M3.1-Flash"],
        )
        presets.insert(key: "deepseek", value: ["deepseek-flash"])
        presets.insert(key: "anthropic", value: ["claude-opus-5-6"])
        return presets
    }

    /// 语音与大模型独立选择，未选择时由系统本机听写。
    tool listeners() -> List[Listener] {
        return voice_catalog()
    }

    /// 对保存、测试和已配置语音复用同一组校验，不传递密钥。
    /// provider: 宿主已核实的厂商编号
    /// model: 当前模型
    /// voice: 是否用于转写
    /// anthropic: 宿主核实的协议
    /// effort: 思考深度
    /// listing: 只列模型时可传空模型
    tool policy(
        provider: String,
        model: String,
        voice: Bool,
        anthropic: Bool,
        effort: String,
        listing: Bool,
    ) -> Result[ModelPolicy, String] {
        return model_policy(
            provider: provider,
            model: model,
            voice: voice,
            anthropic: anthropic,
            effort: effort,
            listing: listing,
        )
    }

    /// 停顿秒数为零时手动结束听写。
    /// seconds: 配置页的停顿值
    tool silence(seconds: I64) -> Result[I64, String] {
        if [0, 3, 5, 8].contains(seconds) {
            return ok(seconds)
        }
        return err("请选择停顿时长。")
    }

    var opening_serial: I64 = 0
    var opening: Option[StudioAttempt] = none

    /// 在首次启动时确定首条输入的接收者，不把输入重新送回提交入口。
    /// origin: 由受信宿主持锁核实的模型和配置代号
    /// head: 仅命令头，普通对话为空
    tool begin_studio(
        origin: StudioOrigin,
        head: String,
        bare: Bool,
        all_items: Bool,
        attached: Bool,
    ) -> Result[StudioOpening, String] {
        hold {
            if origin.revision <= 0 or origin.generation.is_empty() or origin.provider.is_empty() != origin.authority.is_empty() or (
                origin.provider.is_empty()
                and origin.keyed
            ) {
                return err("启动时的模型设置无效。")
            }
            const declaration = studio_declaration(
                provider: origin.provider,
                authority: origin.authority,
                keyed: origin.keyed,
            )?
            const target = desktop_input(
                head: head,
                bare: bare,
                all_items: all_items,
                attached: attached,
                started: true,
                dialogue: false,
                reviewing: false,
            )?
            if opening_serial == 9223372036854775807 {
                return err("本窗口启动编号已用尽，请重新打开 IDE。")
            }
            set opening_serial = opening_serial + 1
            const build = not declaration.is_empty()
            set opening = copy(
                some(StudioAttempt {
                    serial: opening_serial,
                    origin: origin,
                    building: build,
                    target: target,
                }),
            )
            if build {
                return ok(StudioOpening.assemble(
                    serial: opening_serial,
                    timeout_ms: 120000,
                    message: "正在为自定义模型编译主控，按 Esc 可停止。",
                ))
            }
            return ok(StudioOpening.installed(serial: opening_serial))
        }
    }

    /// 编译完成后只能激活，激活完成后只交付一次。旧编号不能消费新请求。
    /// built: 宿主已确认构建结果时为真，已确认主控就绪时为假
    tool continue_studio(
        serial: I64,
        origin: StudioOrigin,
        built: Bool,
    ) -> Result[StudioContinuation, String] {
        hold {
            const stale = "主控启动已过期，未发送请求。"
            const attempt = opening else {
                return err(stale)
            }
            if attempt.serial != serial {
                return err(stale)
            }
            set opening = none
            if attempt.origin != origin or attempt.building != built {
                return err(stale)
            }
            if built {
                var waiting = attempt
                set waiting.building = false
                set opening = copy(some(waiting))
                return ok(StudioContinuation.activate_private(
                    message: "正在启动主控，按 Esc 可停止。",
                ))
            }
            return ok(StudioContinuation.deliver_first(target: attempt.target))
        }
    }

    /// 只取消当前启动。已处理的就绪通知和迟到的取消均不重放。
    tool cancel_studio(serial: I64) -> Bool {
        hold {
            const attempt = opening else {
                return false
            }
            if serial != attempt.serial {
                return false
            }
            set opening = none
            return true
        }
    }

    /// 主控只声明当前自定义连接。内置厂商和离线模式复用随包镜像。
    /// provider: 经过宿主校验的厂商编号
    /// authority: 宿主已规范化并核对的主机与端口
    /// keyed: 该连接是否需要同名凭据
    tool studio_manifest(
        provider: String,
        authority: String,
        keyed: Bool,
    ) -> Result[String, String] {
        return studio_declaration(provider: provider, authority: authority, keyed: keyed)
    }

    /// 按选定接口补齐服务路径。主机和凭据由系统另行检查。
    /// url: 用户填的地址
    /// anthropic: 是否为 messages 格式
    tool endpoint(url: String, anthropic: Bool) -> String {
        return service_endpoint(url: url, anthropic: anthropic)
    }

    /// 试用只用合成静音。获取列表和文字问候无需音频。
    /// list: 获取模型列表
    /// voice: 语音识别页
    tool probe_plan(list: Bool, voice: Bool) -> ProbePlan {
        var sample_ms = 0
        if voice and not list {
            set sample_ms = 1000
        }
        return ProbePlan { limit_ms: 90000, silence_ms: sample_ms }
    }

    /// 只用传输层分类和标准 HTTP 状态描述生成提示，不接收原始错误和响应正文。
    /// kind: 本机传输层的错误分类
    /// status: 标准 HTTP 状态，其他错误传空串
    tool model_failure(kind: String, status: String) -> String {
        return match kind {
            "cancelled" => "请求已取消。"
            "status" => "服务返回 \{status}，请检查凭据、模型和额度。"
            "limit" => "响应过大。"
            "utf8" => "响应不是 UTF-8。"
            "read" => "响应未读完。"
            "incomplete" => "响应未读完。"
            "deadline" => "模型请求超时。"
            _ => "连接模型失败，请检查网络与接口地址。"
        }
    }

    /// 选择模型列表、问候、聊天音频或 multipart 转写。无需接触实际录音。
    /// link: 不含密钥的目标
    /// model: 使用的模型
    /// list: 查询可用模型
    /// voice: 转写
    /// chat: 音频是否放在消息中
    tool prepare(
        link: Connection,
        model: String,
        list: Bool,
        voice: Bool,
        chat: Bool,
    ) -> SettingsRequest {
        const headers = access_headers(req: net.Request.get(link.url), link: link).headers
        const base = base_address(link.url)
        if list {
            var category = "models"
            if voice {
                set category = "voice_models"
            }
            return SettingsRequest {
                headers: headers,
                url: "\{base}/models",
                format: "get",
                body: "",
                attachment: none,
                audio_pointer: "",
                read_as: category,
            }
        }
        if voice {
            if chat {
                const body = "{\"model\":\{json.encode(model)},\"stream\":false,\"messages\":[{\"role\":\"user\",\"content\":[{\"type\":\"input_audio\",\"input_audio\":{\"data\":\"\"}}]}]}"
                return SettingsRequest {
                    headers: headers,
                    url: link.url,
                    format: "json",
                    body: body,
                    attachment: some(
                        AttachmentPlan {
                            media: "audio/wav",
                            field: "",
                            filename: "",
                            text_field: "",
                        },
                    ),
                    audio_pointer: "/messages/0/content/0/input_audio/data",
                    read_as: "voice_message",
                }
            }
            return SettingsRequest {
                headers: headers,
                url: "\{base}/audio/transcriptions",
                format: "multipart",
                body: model,
                attachment: some(
                    AttachmentPlan {
                        media: "audio/wav",
                        field: "file",
                        filename: "speech.wav",
                        text_field: "model",
                    },
                ),
                audio_pointer: "",
                read_as: "voice",
            }
        }
        var extra = ""
        if link.anthropic and not link.effort.is_empty() {
            set extra = ",\"output_config\":\{json.encode(Reasoning { effort: link.effort })}"
        }
        const body = "{\"model\":\{json.encode(model)},\"messages\":[{\"role\":\"user\",\"content\":\"请只回答 OK\"}],\"max_tokens\":256,\"stream\":false\{extra}}"
        return SettingsRequest {
            headers: headers,
            url: link.url,
            format: "json",
            body: body,
            attachment: none,
            audio_pointer: "",
            read_as: "chat",
        }
    }

    /// 将未经信任的接口回答缩成设置窗口所需的内容。
    /// kind: 请求对应的读取方式
    /// data: 服务返回的 JSON
    tool parse_reply(kind: String, data: String) -> Result[String, String] {
        const v = json.parse(data) else {
            return err("服务未返回有效的 JSON。")
        }
        if kind == "models" or kind == "voice_models" {
            const items = json.get[List[json.Value]](value: v, path: "$.data") else {
                return err("未找到模型列表，请手动填写。")
            }
            // 名字只作排序提示，不能据此决定服务能力或丢弃其他选项。
            var names: List[String] = []
            var others: List[String] = []
            var seen: Map[String, Bool] = Map.new()
            for item in items.take(2000) {
                const name = field(v: item, key: "id")
                if name.trim().is_empty() or name.len() > 256 or seen.contains(name) {
                    continue
                }
                seen.insert(key: name, value: true)
                const lower = name.lower()
                const audio = [
                    "asr",
                    "whisper",
                    "transcri",
                    "speech",
                    "sensevoice",
                    "paraformer",
                    "stt",
                ].any(
                    |word| lower.contains(word),
                )
                if audio == (kind == "voice_models") {
                    names.push(name)
                } else {
                    others.push(name)
                }
            }
            for name in others {
                names.push(name)
            }
            if names.is_empty() {
                return err("列表为空，请手动填写。")
            }
            return ok("{\"models\":\{json.encode(names)}}")
        }
        if kind == "chat" {
            if not json.get[List[json.Value]](
                value: v,
                path: "$.content",
            ).is_ok() and not json.get[Map[String, json.Value]](
                value: v,
                path: "$.choices[0].message",
            ).is_ok() {
                return err("未收到有效的对话回答。")
            }
            return ok("{\"status\":\"模型已响应。\"}")
        }
        var path = "$.text"
        if kind == "voice_message" {
            set path = "$.choices[0].message.content"
        }
        const words = json.get[String](value: v, path: path) else {
            return err("语音服务没有返回文字。")
        }
        return ok("{\"status\":\"接口已接受静音样本。\",\"text\":\{json.encode(words.trim())}}")
    }

    /// 移除保存的模型。只移除其中一个时，让下一个已保存模型接替。
    /// current: 一组已保存的模型
    /// provider: 厂商名
    /// model: 留空时移除该厂商下全部模型
    tool forget(current: Profiles, provider: String, model: String) -> Profiles {
        var updated = current
        const previous = updated.profiles.get(provider).unwrap_or([])
        const remaining = previous.filter(|item| item != model)
        if not model.is_empty() and not remaining.is_empty() {
            updated.profiles.insert(key: provider, value: remaining)
        } else {
            updated.profiles.remove(provider)
            if updated.selected == provider {
                set updated.selected = ""
            }
        }
        return updated
    }

    /// 保存设置前验证选择，把本次选中的模型排到该厂商的第一位。
    /// current: 上次保存的模型
    /// provider: 厂商名，空串为离线
    /// model: 模型名
    tool choose(current: Profiles, provider: String, model: String) -> Result[Profiles, String] {
        var saved = current.profiles
        if not provider.is_empty() {
            if not provider.starts_with("custom-") and not services().any(|s| s.id == provider) {
                return err("请选择列表中的厂商。")
            }
            const name = model.trim()
            if name.is_empty() or name.len() > 256 {
                return err("请填写有效的模型名。")
            }
            var models = [name]
            const previous = saved.get(provider).unwrap_or([])
            for item in previous {
                if item != name {
                    models.push(item)
                }
            }
            saved.insert(key: provider, value: models)
        }
        return ok(Profiles { selected: provider, profiles: saved })
    }
}

fn question(
    link: Connection,
    model: String,
    manual: String,
    task: Task,
) -> Result[net.Request, String] {
    const rules =
        \\你在 X IDE 里开发本地应用。下面是 X 手册。用户要求、已有源码和上次诊断在最后一条消息里。
        \\只返回 JSON 对象，键 source 和 tests，值分别为完整 main.x 和 main_test.x 的字符串，不要 Markdown。
        \\包名 work，只有一根 strand App @1，窗口调用 tool reply(input: String) -> String。用用户的语言写 /// 说明，包括 input: 参数。用 keep 保存应用状态。
        \\不要写包清单、外部依赖、网络、文件或进程权限。保留已有功能和有效测试，新功能写能运行的测试。
    const limits = model_limits(provider: link.id, model: model, saved: link.limits)?
    const request = Question {
        model: model,
        messages: [
            Message { role: "user", content: "\{rules}\n\{manual}\n\{rules}" },
            Message { role: "assistant", content: "请给我需求和已有代码。" },
            Message { role: "user", content: json.encode(task) },
        ],
        max_tokens: limits.output,
        stream: false,
    }
    var body = json.encode(request)
    if limits.thinking > 0 {
        set body = "{\"model\":\{json.encode(model)},\"messages\":\{json.encode(request.messages)},\"stream\":false,\"max_tokens\":\{limits.output},\"thinking_budget\":\{limits.thinking}}"
    }
    if link.anthropic and not link.effort.is_empty() {
        set body = json.encode(
            DeepQuestion {
                model: model,
                messages: request.messages,
                max_tokens: request.max_tokens,
                stream: false,
                output_config: Reasoning { effort: link.effort },
            },
        )
    }
    if link.url.is_empty() or model.trim().is_empty() {
        return err("还没选择模型。先输入 /帮助 查看离线操作和模型设置。")
    }
    limits.check_input(estimate_tokens(body.len()))?
    return authorized(link: link, body: body)
}

// 两条线共用凭据名和请求头规则。真实密钥只能在核准目的地后由发送端填入。
fn access_headers(req: net.Request, link: Connection) -> net.Request {
    if link.anthropic {
        const versioned = req.with_header(name: "anthropic-version", value: "2023-06-01")
        if link.keyed {
            return versioned.with_key(header: "x-api-key", key: link.id)
        }
        return versioned
    }
    if link.keyed {
        return req.with_bearer(link.id)
    }
    return req
}

fn authorized(link: Connection, body: String) -> Result[net.Request, String] {
    const req = net.Request.post(url: link.url, body: body, content_type: "application/json")
    return ok(access_headers(req: req, link: link))
}

fn answer(anthropic: Bool, response: net.Response) -> Result[Code, String] {
    if not response.is_ok() {
        if response.status == 400 {
            return err("模型服务返回 HTTP 400，请检查模型名和接口。有的模型输出上限较低，可在模型设置中调小最大输出。")
        }
        return err("模型服务返回 HTTP \{response.status}，请检查模型名、额度和凭据。")
    }
    const value = json.parse(response.text()) else {
        return err("模型服务的回答不是 JSON。")
    }
    const path = match anthropic {
        true => "$.content[0].text"
        false => "$.choices[0].message.content"
    }
    const content = json.get[String](value: value, path: path) else {
        return err("没有收到模型的正文，请检查服务类型。")
    }
    const parts = content.trim().split("\u{60}\u{60}\u{60}")
    var raw = content
    if parts.len() == 3 and parts[0].is_empty() and parts[2].is_empty() {
        set raw = parts[1].trim()
        if raw.starts_with("json") {
            set raw = text.slice(s: raw, start: 4, end: raw.len()).trim()
        }
    }
    const code = json.decode_strict[Code](raw) else {
        return err("模型应返回只含 source、tests 的 JSON 对象。")
    }
    if code.source.trim().is_empty() or code.tests.trim().is_empty() {
        return err("模型必须同时给出程序和测试。")
    }
    return ok(code)
}

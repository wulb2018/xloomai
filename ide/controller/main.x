use std.fs
use std.hash
use std.encode
use std.json
use std.text

/// 对应桌面版聊天选择和 voice 子对象。模型列表首项为当前模型。
pub record Selection {
    selected: String
    profiles: Map[String, List[String]]
}

/// 自定义服务的非秘密配置。主控不得将地址作为凭据授权。
pub record Custom {
    id: String
    name: String
    url: String
    anthropic: Bool
    keyed: Bool
}

/// 以 token 为单位。独立思考预算不适用时为零。
pub record Limits {
    context: I64
    output: I64
    thinking: I64
}

/// 兼容仅保存厂商与模型的旧版 settings.json。
pub record Settings {
    selected: String
    profiles: Map[String, List[String]]
    voice: Selection
    pause: I64
    custom: List[Custom]
    efforts: Map[String, String]
    limits: Map[String, Map[String, Limits]]
}

/// 不把文件内容或凭据带入错误报告。
pub choice Problem {
    storage(cause: fs.FsErr)
    writable
    damaged
    large
    stale
    exhausted
    invalid
}

/// 设置页的状态。fresh 表示首次启动，damaged 表示只允许离线恢复。
pub choice Load {
    fresh
    loaded
    damaged
}

/// 仅展示已选名称。凭据、厂商地址与完整目录不交给页面。
pub record Pick {
    provider: String
    model: String
}

/// 仅在本实例内有效的读取代号。
pub record View {
    revision: I64
    state: Load
    chat: Option[Pick]
    voice: Option[Pick]
    pause: I64
}

/// 返回给可信设置桥，再由 Settings.bind_model 和宿主分别核查模型、地址和凭据。
pub record Route {
    chosen: Pick
    custom: Option[Custom]
    effort: String
    limits: Option[Limits]
    voice: Bool
    pause: I64
}

fn blank() -> Settings {
    return Settings {
        selected: "",
        profiles: Map.new(),
        voice: Selection { selected: "", profiles: Map.new() },
        pause: 5,
        custom: [],
        efforts: Map.new(),
        limits: Map.new(),
    }
}

fn selected(slot: Selection) -> Option[Pick] {
    if slot.selected.is_empty() {
        return none
    }
    const names = slot.profiles.get(slot.selected).unwrap_or([])
    if names.is_empty() {
        return none
    }
    return some(Pick { provider: slot.selected, model: names[0] })
}

fn valid(slot: Selection, ids: Map[String, Bool]) -> Bool {
    if not slot.selected.is_empty() and not slot.profiles.contains(slot.selected) {
        return false
    }
    for id in slot.profiles.keys() {
        if id.trim().is_empty() or (id.starts_with("custom-") and not ids.contains(id)) {
            return false
        }
        const names = slot.profiles.get(id).unwrap_or([])
        if names.is_empty() {
            return false
        }
        for name in names {
            if name.trim().is_empty() or name.len() > 256 {
                return false
            }
        }
    }
    return true
}

fn decode(raw: Bytes) -> Option[Settings] {
    const decoded = text.decode(raw) else {
        return none
    }
    var source = decoded
    if source.starts_with("\u{FEFF}") {
        set source = text.slice(s: source, start: 1, end: source.len())
    }
    const parsed = json.parse(source) else {
        return none
    }
    var fields = match parsed {
        object(entries) => entries
        _ => {
            return none
        }
    }
    const defaults = blank()
    if not fields.contains("voice") {
        fields.insert(key: "voice", value: json.to_value(defaults.voice))
    }
    if not fields.contains("pause") {
        fields.insert(key: "pause", value: json.Value.int(5))
    }
    if not fields.contains("efforts") {
        fields.insert(key: "efforts", value: json.to_value(defaults.efforts))
    }
    if not fields.contains("limits") {
        fields.insert(key: "limits", value: json.to_value(defaults.limits))
    }
    if not fields.contains("custom") {
        fields.insert(key: "custom", value: json.to_value(defaults.custom))
    }
    const extras = fields.get("custom") else {
        return none
    }
    const vendors = match extras {
        list(values) => values
        _ => {
            return none
        }
    }
    var completed: List[json.Value] = []
    for vendor in vendors {
        var item = match vendor {
            object(entries) => entries
            _ => {
                return none
            }
        }
        if not item.contains("keyed") {
            item.insert(key: "keyed", value: json.Value.bool(false))
        }
        if not item.contains("anthropic") {
            item.insert(key: "anthropic", value: json.Value.bool(false))
        }
        completed.push(json.Value.object(item))
    }
    fields.insert(key: "custom", value: json.Value.list(completed))
    const normalized = json.encode(json.Value.object(fields))
    const config = json.decode_strict[Settings](normalized) else {
        return none
    }
    var settings = config
    var ids: Map[String, Bool] = Map.new()
    for v in settings.custom {
        if not v.id.starts_with(
            "custom-",
        ) or v.id.len() <= 7 or ids.contains(
            v.id,
        ) or v.name.trim().is_empty() or v.url.trim().is_empty() {
            return none
        }
        ids.insert(key: v.id, value: true)
    }
    const chat = Selection { selected: settings.selected, profiles: settings.profiles }
    if not valid(slot: chat, ids: ids) or not valid(
        slot: settings.voice,
        ids: ids,
    ) or settings.pause < 0 {
        return none
    }
    for provider in settings.limits.keys() {
        const names = settings.profiles.get(provider) else {
            return none
        }
        const entries = settings.limits.get(provider) else {
            return none
        }
        for name in entries.keys() {
            const limits = entries.get(name) else {
                return none
            }
            if not names.contains(name) or not valid_limits(
                provider: provider,
                model: name,
                limits: limits,
            ) {
                return none
            }
        }
    }
    if not [0, 3, 5, 8].contains(settings.pause) {
        set settings.pause = 5
    }
    return some(settings)
}

/// 宿主在同一把设置锁内从 Configuration 交给临时 Editor，不含凭据。
pub record PublicationPlan {
    source: Option[String]
    change: Change
    proposed: Prepared
}

/// 只有文件与待发布内容一致且回执有效，才能恢复路由和决定是否重启主控。
pub record DesktopPublication {
    revision: I64
    warning: Bool
    restart: Bool
}

fn source_digest(raw: Option[Bytes]) -> Option[String] {
    const data = raw else {
        return none
    }
    return some(encode.hex(hash.sha256(data)))
}

/// 只读设置主控。每次打开和实际使用前都读取固定文件。
strand Configuration @1 {
    need home: fs.Folder@1
    keep revision: I64 = 0
    var opened: Bool = false
    var original: Option[Bytes] = none
    var pending: Option[Prepared] = none
    var probe_serial: I64 = 0
    var active_probe: Option[I64] = none

    fn read() -> Result[Option[Bytes], Problem] {
        if home.can_write() {
            return err(Problem.writable)
        }
        const raw = home.read(path: "settings.json", start: 0, len: 1048577) else |why| {
            match why {
                missing(_) => {
                    return ok(none)
                }
                _ => {
                    return err(Problem.storage(why))
                }
            }
        }
        if raw.len() > 1048576 {
            return err(Problem.large)
        }
        return ok(some(raw))
    }

    fn refresh() -> Result[Draft, Problem] {
        set active_probe = none
        set opened = false
        set original = none
        set pending = none
        if revision == 9223372036854775807 {
            return err(Problem.exhausted)
        }
        set revision = revision + 1
        const raw = read()?
        set original = copy(raw)
        set opened = true
        const bytes = raw else {
            return ok(Draft { revision: revision, state: Load.fresh, current: some(blank()) })
        }
        const config = decode(bytes) else {
            return ok(Draft { revision: revision, state: Load.damaged, current: none })
        }
        return ok(Draft { revision: revision, state: Load.loaded, current: some(config) })
    }

    fn checked(expected: I64) -> Result[Option[Bytes], Problem] {
        if not opened or expected != revision {
            return err(Problem.stale)
        }
        const raw = read() else |why| {
            set opened = false
            return err(why)
        }
        if raw != original {
            set opened = false
            return err(Problem.stale)
        }
        return ok(raw)
    }

    /// 核对设置原件并返回跨重启稳定的摘要，窗口修订号只检查当前调用。
    tool stamp(expected: I64) -> Result[String, Problem] {
        hold {
            const raw = checked(expected)? else {
                return err(Problem.stale)
            }
            return ok(encode.hex(hash.sha256(raw)))
        }
    }

    /// 读取旧版配置。读取失败立即作废旧选择。
    tool load() -> Result[View, Problem] {
        hold {
            const loaded = refresh()?
            const config = loaded.current.unwrap_or(blank())
            const chat = Selection { selected: config.selected, profiles: config.profiles }
            return ok(View {
                revision: loaded.revision,
                state: loaded.state,
                chat: selected(chat),
                voice: selected(config.voice),
                pause: config.pause,
            })
        }
    }

    /// 仅供持有设置目录的可信桌面宿主初始化使用。
    tool snapshot() -> Result[Draft, Problem] {
        hold {
            return refresh()
        }
    }

    /// 一次只保留一个设置试用。允许测试未保存的草稿，不授予网络或凭据。
    /// expected: 打开面板时的修订号
    tool begin_probe(expected: I64) -> Result[I64, Problem] {
        hold {
            const raw = checked(expected)?
            match raw {
                some(bytes) => {
                    if decode(bytes).is_none() {
                        return err(Problem.damaged)
                    }
                }
                none => {}
            }
            if probe_serial == 9223372036854775807 {
                return err(Problem.exhausted)
            }
            set probe_serial = probe_serial + 1
            set active_probe = some(probe_serial)
            return ok(probe_serial)
        }
    }

    /// 旧请求或重复交回不能消费当前试用。取消不要求原文件仍可读。
    /// expected: 发起时的修订号
    /// serial: 仅由本线签发，不能用页面编号替代
    /// deliver: 是否准备把结果交给设置页
    tool finish_probe(expected: I64, serial: I64, deliver: Bool) -> Result[Bool, Problem] {
        hold {
            if expected != revision or active_probe != some(serial) {
                return err(Problem.stale)
            }
            set active_probe = none
            if deliver {
                checked(expected)?
            }
            return ok(deliver)
        }
    }

    /// 宿主持有设置写锁后生成一次发布内容，未确认期间禁止继续路由。
    /// expected: 此实例打开时的修订号
    /// change: 已核验的非秘密变更
    tool prepare(expected: I64, change: Change) -> Result[Prepared, Problem] {
        hold {
            const raw = checked(expected)?
            if revision == 9223372036854775807 {
                return err(Problem.exhausted)
            }
            const plan = prepare_change(raw: raw, change: change)?
            set active_probe = none
            set opened = false
            set pending = copy(some(plan))
            return ok(plan)
        }
    }

    /// 生成桌面发布计划，原件缺失与空文件分别表示。准备成功后须用 desktop_published 核对发布回执。
    tool prepare_desktop(expected: I64, change: Change) -> Result[PublicationPlan, Problem] {
        hold {
            const prepared = prepare(expected: expected, change: change)?
            return ok(
                PublicationPlan {
                    source: source_digest(original),
                    change: change,
                    proposed: prepared,
                },
            )
        }
    }

    /// 宿主仍持有锁。仅在固定文件与发布内容逐字节相同时恢复路由。
    /// expected: 生成内容时的修订号
    tool published(expected: I64) -> Result[I64, Problem] {
        hold {
            if expected != revision {
                return err(Problem.stale)
            }
            const plan = pending else {
                return err(Problem.stale)
            }
            const wanted = some(plan.content.bytes())
            set pending = none
            const raw = read()?
            if raw != wanted {
                return err(Problem.stale)
            }
            set revision = revision + 1
            set original = copy(raw)
            set opened = true
            return ok(revision)
        }
    }

    /// 可信宿主仍持有写锁，已独立核对原件备份、文件内容和发布代。
    /// number: 创建备份时使用的本次编号
    /// saved: 同一次 Editor.publish_locked 返回的完整回执
    tool desktop_published(
        expected: I64,
        number: I64,
        saved: Saved,
    ) -> Result[DesktopPublication, Problem] {
        hold {
            if expected != revision {
                return err(Problem.stale)
            }
            const plan = pending else {
                return err(Problem.stale)
            }
            var name: Option[String] = none
            if plan.backup {
                set name = some("settings-\{number}.bak")
            }
            const evidence = saved.evidence
            const warning = saved.warning.is_some()
            if number <= 0 or name != saved.backup or evidence.visible != some(
                true,
            ) or not evidence.file_synced or evidence.directory_synced == warning {
                set pending = none
                return err(Problem.stale)
            }
            const next = published(expected)?
            return ok(DesktopPublication {
                revision: next,
                warning: warning,
                restart: plan.restart,
            })
        }
    }

    /// 核对页面代号和原始字节。调用方不能指定厂商、模型、地址或密钥。
    tool route(expected: I64, voice: Bool) -> Result[Option[Route], Problem] {
        hold {
            const raw = checked(expected)?
            const bytes = raw else {
                return ok(none)
            }
            const config = decode(bytes) else {
                return err(Problem.stale)
            }
            return ok(config.route_for(voice))
        }
    }
}

fn (config: Settings) route_for(voice: Bool) -> Option[Route] {
    var slot = Selection { selected: config.selected, profiles: config.profiles }
    if voice {
        set slot = config.voice
    }
    const choice_now = selected(slot) else {
        return none
    }
    var extra: Option[Custom] = none
    for v in config.custom {
        if v.id == slot.selected {
            set extra = some(v)
        }
    }
    var effort = ""
    var limits: Option[Limits] = none
    if not voice {
        const entries = config.limits.get(slot.selected).unwrap_or(Map.new())
        set limits = entries.get(choice_now.model)
        set effort = config.efforts.get(slot.selected).unwrap_or("")
    }
    return some(
        Route {
            chosen: choice_now,
            custom: extra,
            effort: effort,
            limits: limits,
            voice: voice,
            pause: config.pause,
        },
    )
}

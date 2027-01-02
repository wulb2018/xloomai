use std.json
use std.fs
use std.text
use std.project
use std.encode
use std.hash

record ProjectFiles {
    files: Map[String, String]
}

fn safe_path(path: String) -> Bool {
    return not path.is_empty() and not path.contains(
        "\\",
    ) and not path.contains(":") and path.split("/").all(
        |p| not p.is_empty() and not p.starts_with(".") and not p.ends_with(".") and p.trim() == p,
    )
}

fn source_path(path: String) -> Bool {
    if not safe_path(path) {
        return false
    }
    if path.starts_with("ui/") {
        return ["html", "css", "js", "svg", "json"].any(|ext| path.ends_with(".\{ext}"))
    }
    return path == "x.pack" or path.ends_with(".x") or path.ends_with(".md") or path.ends_with(
        ".txt",
    ) or path.ends_with(
        ".json",
    )
}

fn revise(before: ProjectFiles, call: Action) -> Result[ProjectFiles, String] {
    const path = field(v: call.args, key: "path")
    if not source_path(path) {
        return err("只允许 X 项目源文件和 ui/ 下的界面文件。")
    }
    var files = before.files
    var next = ""
    if call.name == "write_file" {
        const value = json.get[String](value: call.args, path: "$.content") else {
            return err("缺少 content。")
        }
        set next = value
    } else {
        const old = files.get(path) else {
            return err("没有这个文件。")
        }
        if call.name == "delete_file" {
            files.remove(path)
            return ok(ProjectFiles { files: files })
        }
        if call.name != "edit_file" {
            return err("未知操作。")
        }
        const find = field(v: call.args, key: "old")
        const replacement = json.get[String](value: call.args, path: "$.new") else {
            return err("缺少 new。")
        }
        if find.is_empty() or old.split(find).len() != 2 {
            return err("old 必须在文件里恰好出现一次。")
        }
        set next = text.replace(s: old, old: find, new: replacement)
    }
    files.insert(key: path, value: next)
    return ok(ProjectFiles { files: files })
}

// 对独立编译区应用差量。网页资源不能交给编译器。
fn sync_sources(files: Map[String, String], entries: List[project.Entry]) -> List[project.Change] {
    var changes: List[project.Change] = []
    for entry in entries {
        const old = project.Source { text: "", rev: entry.rev }
        const path = entry.path
        const body = files.get(path) else {
            changes.push(project.Change.remove(path: path, old: old))
            continue
        }
        changes.push(project.Change.edit(path: path, old: old, text: body))
    }
    for path in files.keys() {
        if not path.starts_with("ui/") and not entries.any(|e| e.path == path) {
            changes.push(project.Change.create(path: path, text: files.get(path).unwrap_or("")))
        }
    }
    return changes
}

fn grep_sources(files: Map[String, String], term: String) -> String {
    var found: List[String] = []
    for path in files.keys() {
        const lines = text.lines(files.get(path).unwrap_or(""))
        for i in 0..lines.len() {
            if lines[i].contains(term) {
                found.push("\{path}:\{i + 1}  \{lines[i]}")
                if found.len() >= 100 {
                    break
                }
            }
        }
        if found.len() >= 100 {
            break
        }
    }
    return text.join(parts: found, sep: "\n")
}

fn description_of(content: String) -> String {
    for line in text.lines(content).take(32) {
        if line.starts_with("description:") {
            return clipped(s: text.slice(s: line, start: 12, end: line.len()).trim(), limit: 256)
        }
    }
    return ""
}

fn unit_label(label: String) -> Bool {
    return simple_name(label) and label.chars().all(
        |c| (c >= 'a' and c <= 'z') or c == '_' or (c >= '0' and c <= '9'),
    ) and label.chars()[0] >= 'a'
}

fn needs_review(call: Action) -> Bool {
    const name = call.name
    return (
        name == "run"
        and has_access(call.args)
    ) or shell_action(name) or disk_action(name) or web_action(name) or [
        "save_skill",
        "helpers",
        "remember",
        "delete_file",
        "restore_version",
        "use_connector",
        "deliver",
    ].contains(name) or (
        (name == "schedule" or name == "connectors")
        and field(v: call.args, key: "action") != "list"
    )
}

fn inspection(message: String) -> Panel {
    return Panel { meter: "", message: message, image: "", screen: "", io: "", review: true }
}

fn studio_help() -> String {
    return "直接说需求，或用 /技能名 加任务。\n/技能　/接工具　/记忆　/计划 需求　/放手　/定时　/应用　/检查导出　/版本　/换版记录　/恢复备份 编号　/恢复版本 版本号　/切换版本 版本号　/退回上一版　/应用凭据\n/打开软件 打开已交付的软件　/软件文件夹\n/新对话　/继续　/后台　/后台 全部　/停止后台 编号　/整理　/用量　/模型　/设置\n/文本项目　进入单线应用模式，/智能体 返回。\n/示例　/源码　/编译　/运行　/预览 需求　/撤回\n工具申请需要你确认。历史对话、技能和已读取的文件可能发给选择的模型。"
}

// 本机交付记录。摘要用于一致性检查，不是发布者签名。
record Delivery {
    format: I64
    app: String
    number: I64
    source: String
    checksum: String
    access: String
    methods: Map[String, List[String]]
    passed: I64
}

fn fingerprint(raw: String) -> String {
    return encode.hex(hash.sha256(raw.bytes()))
}

fn access_stamp(surface: Surface) -> Result[String, String] {
    if not has_access(surface.permissions) {
        return ok("")
    }
    // 常驻工具按镜像序号绑定。连同顺序核对，不写入实际参数和路径。
    const flags = launch_flags(
        surface: surface,
        options: surface.permissions,
        storage: "<app-data>",
    )?
    return ok(fingerprint(json.encode([surface.images.map(|item| item.name), flags])))
}

fn delivery_record(
    surface: Surface,
    edition: I64,
    source: String,
    passed: I64,
) -> Result[String, String] {
    return ok(json.encode(Delivery {
        format: 1,
        app: surface.name,
        number: edition,
        source: source,
        checksum: fingerprint(source),
        access: access_stamp(surface)?,
        methods: surface.methods,
        passed: passed,
    }))
}

fn read_delivery(raw: String, app: String, edition: I64) -> Result[Delivery, String] {
    const entry = json.decode_strict[Delivery](raw) else {
        if not json.decode_strict[ProjectFiles](raw).is_ok() {
            return err("历史版本不可读。")
        }
        return ok(Delivery {
            format: 0,
            app: app,
            number: edition,
            source: raw,
            checksum: fingerprint(raw),
            access: "",
            methods: Map.new(),
            passed: 0,
        })
    }
    if entry.format != 1 or entry.app != app or entry.number != edition or entry.passed < 0 or entry.checksum != fingerprint(
        entry.source,
    ) {
        return err("交付记录与项目、版本号或源码不匹配。")
    }
    return ok(entry)
}

fn check_delivery(entry: Delivery, surface: Surface) -> Result[Unit, String] {
    if entry.format == 0 and has_access(surface.permissions) {
        return err("旧存档没有权限记录，无法沿用当前授权。可用 /恢复版本 只恢复源码。")
    }
    if entry.access != access_stamp(surface)? {
        return err("目标版的运行权限或线顺序与当前实例不一致，未换版。可用 /恢复版本 只恢复源码，重新试运行并核对权限。")
    }
    return ok(())
}

record RestoreRequest {
    receipt: String
    app: String
    number: I64
    before: String
    updated: String
}

fn restore_summary(before: ProjectFiles, updated: ProjectFiles) -> Result[String, String] {
    var names: Map[String, Bool] = Map.new()
    var added = 0
    var edited = 0
    var removed = 0
    for path in updated.files.keys() {
        if not source_path(path) or names.contains(path.lower()) {
            return err("历史版本含有无效或重名文件。")
        }
        names.insert(key: path.lower(), value: true)
        if not before.files.contains(path) {
            set added = added + 1
        } else if before.files.get(path) != updated.files.get(path) {
            set edited = edited + 1
        }
    }
    for path in before.files.keys() {
        if not updated.files.contains(path) {
            set removed = removed + 1
        }
    }
    if not updated.files.contains("x.pack") {
        return err("历史版本缺少 x.pack。")
    }
    if added == 0 and edited == 0 and removed == 0 {
        return err("当前源码与历史版本一致，没有写入。")
    }
    return ok("新增 \{added} 个文件，修改 \{edited} 个，移除 \{removed} 个。")
}

fn next_version(archives: List[String], exports: List[String]) -> Result[I64, String] {
    var last = 0
    for file in archives {
        if file.len() <= 5 or not file.lower().ends_with(".json") {
            continue
        }
        const stem = text.slice(s: file, start: 0, end: file.len() - 5)
        const n = text.parse_int(stem).unwrap_or(0)
        if n > last {
            set last = n
        }
    }
    for dir in exports {
        const n = text.parse_int(dir).unwrap_or(0)
        if n > last {
            set last = n
        }
    }
    if last == 9223372036854775807 {
        return err("版本号已用完，未导出。")
    }
    return ok(last + 1)
}

// 内容只写一次。每次改名表示刚刚确认的阶段，保留未决记录供重启核对。
record SwitchTicket {
    app: String
    serial: I64
    target: I64
    before: String
    updated: String
    receipt: String
}

record SwitchLog {
    ticket: SwitchTicket
    stage: String
}

record SwitchCheck {
    journal: SwitchLog
    source: String
    receipt: String
}

fn backup_root(ticket: SwitchTicket) -> String {
    return "checkpoints/\{ticket.app}/\{ticket.serial}"
}

fn log_path(journal: SwitchLog) -> String {
    return "switches/\{journal.ticket.app}/\{journal.ticket.serial}.\{journal.stage}.json"
}

fn needs_check(stage: String) -> Bool {
    return ["backup", "pending", "applied", "unsaved", "unsaved_synced"].contains(stage)
}

fn switch_stage(stage: String) -> String {
    if stage == "backup" {
        return "换版前备份未确认完成，尚未发送换版请求。"
    }
    if stage == "pending" {
        return "已准备发送换版请求，宿主结果未知。请勿重复发送。"
    }
    if stage == "applied" {
        return "运行实例已换版，源码写回未确认。"
    }
    if stage == "unsaved" {
        return "运行实例已换版，数据保存失败，源码写回未确认。"
    }
    if stage == "unsaved_synced" {
        return "运行实例与源码已换版，数据保存失败。"
    }
    if stage == "complete" {
        return "宿主已确认换版，项目源码已写回。"
    }
    if stage == "rejected" {
        return "宿主拒绝换版，保留原版。"
    }
    return ""
}

record TrialImage {
    name: String
    file: fs.Entry
    chunks: List[Bytes]
    tools: List[ToolInfo]
}

// 仅在本机保存。配置是待审批的声明，不能作为启动授权。
record BuildStamp {
    strand_name: String
    size: I64
    code: String
    tools: String
}

record LocalRelease {
    format: I64
    app: String
    edition: I64
    source: String
    receipt: String
    state_format: String
    dependencies: String
    images: List[BuildStamp]
    methods: Map[String, List[String]]
    permissions: json.Value
    access: String
}

record CopyReview {
    backup: Bool
    release: LocalRelease
    identity: String
}

record CopySelection {
    change: RestoreRequest
    review: CopyReview
}

fn copy_root(review: CopyReview) -> String {
    var kind = "version"
    if review.backup {
        set kind = "backup"
    }
    return "copies/\{review.release.app}/\{kind}-\{review.release.edition}-\{review.identity}"
}

fn build_stamp(image: TrialImage) -> BuildStamp {
    return BuildStamp {
        strand_name: image.name,
        size: image.file.size,
        code: fingerprint(json.encode(image.chunks)),
        tools: fingerprint(json.encode(image.tools)),
    }
}

fn dependency_stamp(source: String) -> Result[String, String] {
    const program = json.decode_strict[ProjectFiles](source) else {
        return err("无法核对版本的项目清单。")
    }
    return ok(fingerprint(json.encode([program.files.get("x.pack"), program.files.get("x.lock")])))
}

// 只保留用于启动的声明，不保存模型说明和样例正文。
fn local_permissions(options: json.Value) -> json.Value {
    var result: Map[String, json.Value] = Map.new()
    for group in ["network", "keys", "files", "background", "programs", "folders"] {
        var items: List[json.Value] = []
        for item in resources(options: options, name: group) {
            if group == "network" {
                items.push(item)
            } else {
                var values: Map[String, json.Value] = Map.new()
                const keys = match group {
                    "keys" => ["strand", "name"]
                    "background" => ["strand", "tool"]
                    "folders" => ["strand", "need", "path", "write"]
                    "programs" => ["strand", "need", "program"]
                    _ => ["strand", "need"]
                }
                for key in keys {
                    if key == "write" {
                        if json.get[Bool](value: item, path: "$.write").unwrap_or(false) {
                            values.insert(key: key, value: json.to_value(true))
                        }
                    } else {
                        const attr = field(v: item, key: key)
                        if not attr.is_empty() {
                            values.insert(key: key, value: json.to_value(attr))
                        }
                    }
                }
                items.push(json.Value.object(values))
            }
        }
        if not items.is_empty() {
            result.insert(key: group, value: json.to_value(items))
        }
    }
    return json.Value.object(result)
}

fn describe_build(
    surface: Surface,
    images: List[BuildStamp],
    edition: I64,
    source: String,
    receipt: String,
) -> Result[LocalRelease, String] {
    const access = access_stamp(surface)?
    var filtered = surface
    set filtered.permissions = local_permissions(surface.permissions)
    if access != access_stamp(filtered)? or images.map(
        |i| i.strand_name,
    ) != surface.images.map(|i| i.name) {
        return err("应用声明与构建不一致。")
    }
    return ok(LocalRelease {
        format: 1,
        app: surface.name,
        edition: edition,
        source: fingerprint(source),
        receipt: receipt,
        state_format: "x.keep 1",
        dependencies: dependency_stamp(source)?,
        images: images,
        methods: surface.methods,
        permissions: filtered.permissions,
        access: access,
    })
}

fn release_profile(app: String, edition: I64) -> String {
    return "access/\{app}/\{edition}.json"
}

// 交付给另一个窗口看的说明。source 与软件自带的源码相符时才显示。
record Handover {
    source: String
    message: String
}

// 一次交付从写好成品到确认打开的依据。
record Shipment {
    app: String
    file: String
    said: String
    // 换掉的是正在运行的这个软件自己。
    here: Bool
    surface: Surface
}

record HandoffOrder {
    action: String
    app: String
    file: String
    here: Bool
    limit_ms: I64
}

// 只说明要做哪一步。真正的位置、归属和启动命令由宿主核对。
fn handoff(action: String, job: Shipment) -> Exchange {
    return handoff_order(
        HandoffOrder {
            action: action,
            app: job.app,
            file: job.file,
            here: job.here,
            limit_ms: 120000,
        },
    )
}

// 打开已经交付的软件，或者打开存放它的文件夹。只说应用名，文件由宿主按归属查找。
fn shelf_order(action: String, app: String) -> Exchange {
    return handoff_order(
        HandoffOrder { action: action, app: app, file: "", here: false, limit_ms: 10000 },
    )
}

fn handoff_order(order: HandoffOrder) -> Exchange {
    return Exchange {
        credential: "",
        target: json.to_value(order),
        channel: "handoff",
        start: true,
        finish: false,
        write: "",
        read: false,
        headers: Map.new(),
    }
}

fn handoff_reply(packet: json.Value) -> Result[String, String] {
    const why = field(v: packet, key: "error")
    if not why.is_empty() {
        return err(why)
    }
    const place = field(v: packet, key: "body")
    if place.is_empty() {
        return err("宿主没有说明结果。")
    }
    return ok(place)
}

// 给页面加上标记，让它一打开就展开应用信息。
fn announced(panel: Panel) -> Panel {
    var shown = panel
    match as_json(panel.screen) {
        object(fields) => {
            var page = fields
            page.insert(key: "notice", value: json.to_value(true))
            set shown.screen = json.encode(json.Value.object(page))
        }
        _ => {}
    }
    return shown
}

record LiveSwitch {
    independent: Option[CopyReview]
    parallel: Bool
    images: List[TrialImage]
    request: RestoreRequest
    surface: Surface
}

fn version_number(entry: String) -> I64 {
    if entry.len() <= 5 or not entry.ends_with(".json") {
        return 0
    }
    const stem = text.slice(s: entry, start: 0, end: entry.len() - 5)
    const index = text.parse_int(stem).unwrap_or(0)
    if index < 1 or stem != "\{index}" {
        return 0
    }
    return index
}

// 只复用当前栈外的一个槽。新索引先于源码发布，两种源码各自指向有效的栈。
record UndoEntry {
    position: I64
    digest: String
}

record UndoHead {
    source: String
    steps: List[UndoEntry]
}

record UndoTurn {
    stamp: String
    original: UndoHead
}

record UndoIndex {
    app: String
    prior: UndoHead
    next: UndoHead
    proof: String
}

fn undo_proof(index: UndoIndex) -> String {
    return fingerprint("\{index.app}\n\{json.encode(index.prior)}\n\{json.encode(index.next)}")
}

fn undo_head(raw: String, app: String, source: String) -> Result[UndoHead, String] {
    const index = json.decode_strict[UndoIndex](raw) else {
        return err("撤回索引不可读，请检查 undo 目录。")
    }
    if index.app != app or index.prior.source == index.next.source or index.proof != undo_proof(
        index,
    ) {
        return err("撤回索引与项目不符。")
    }
    var head = index.next
    if index.prior.source == source {
        set head = index.prior
    }
    if head.source != source or head.steps.len() > 20 {
        return err("源码与撤回记录不一致，请先核对项目和 undo 目录。")
    }
    var occupied: List[I64] = []
    for step in head.steps {
        if step.position < 0 or step.position > 20 or occupied.contains(
            step.position,
        ) or step.digest.len() != 64 {
            return err("撤回记录已损坏。")
        }
        occupied.push(step.position)
    }
    return ok(head)
}

fn undo_position(steps: List[UndoEntry]) -> Result[I64, String] {
    for i in 0..21 {
        if not steps.any(|entry| entry.position == i) {
            return ok(i)
        }
    }
    return err("没有可用的撤回位置。")
}

// 交付历史与撤回栈完全独立。只识别本 IDE 生成的完整交付记录。
record EditionStamp {
    edition: I64
    digest: String
}

record EditionReview {
    app: String
    source: String
    retained: List[EditionStamp]
    retire: List[EditionStamp]
}

fn edition_stamp(raw: String, app: String, edition: I64) -> Option[EditionStamp] {
    const entry = read_delivery(raw: raw, app: app, edition: edition) else {
        return none
    }
    if entry.format != 1 or raw != json.encode(entry) {
        return none
    }
    const project_files = json.decode_strict[ProjectFiles](entry.source) else {
        return none
    }
    if not project_files.files.contains("x.pack") {
        return none
    }
    return some(EditionStamp { edition: edition, digest: fingerprint(raw) })
}

record Edition {
    number: I64
    source: String
}

// 成品放在工作资料旁边的“软件”文件夹。只用来告诉模型，实际位置由宿主决定。
fn shelf_folder(desk: String) -> String {
    const parts = text.replace(s: desk, old: "/", new: "\\").split("\\")
    const above = text.join(parts: parts.take(parts.len() - 1), sep: "\\")
    // “软件”是宿主实际使用的目录名，不翻。
    return "\{above}\\\u{8f6f}\u{4ef6}\\"
}

// 字符串和路径计算只处理已有数据。文件操作通过显式绑定的提供方执行。
use std.encode
use std.io
use std.text
use std.time
use std.system

/// 原始系统字符串。保留非文本数据和嵌零。
pub choice OsString {
    linux(data: Bytes)
    windows(units: List[U16])
}

/// 从 Unicode 文本产生 Windows 原始单元。
pub fn wide(value: String) -> OsString {
    var out: List[U16] = []
    for c in value.chars() {
        const n = text.code(c)
        if n < 65536 {
            out.push(narrow[U16](n).unwrap_or(0))
        } else {
            const v = n - 65536
            out.push(narrow[U16](55296 + (v / 1024)).unwrap_or(0))
            out.push(narrow[U16](56320 + (v % 1024)).unwrap_or(0))
        }
    }
    return OsString.windows(out)
}

fn decoded(units: List[U16], lossy: Bool) -> Option[String] {
    var chars: List[Char] = []
    var i = 0
    while i < units.len() {
        var n: U32 = widen(units[i])
        set i = i + 1
        if n >= 55296 and n < 56320 and i < units.len() {
            const low: U32 = widen(units[i])
            if low >= 56320 and low < 57344 {
                set n = 65536 + ((n - 55296) * 1024) + (low - 56320)
                set i = i + 1
            }
        }
        const c = text.from_code(n)
        if c.is_none() and not lossy {
            return none
        }
        chars.push(c.unwrap_or('�'))
    }
    return some(text.from_chars(chars))
}

/// 严格转换，允许嵌零。
pub fn (s: OsString) strict() -> Option[String] {
    return match s {
        linux(data) => text.decode(data)
        windows(units) => decoded(units: units, lossy: false)
    }
}

/// 仅用于展示，不可反推身份。
pub fn (s: OsString) display() -> String {
    return match s {
        linux(data) => text.decode_lossy(data)
        windows(units) => decoded(units: units, lossy: true).unwrap_or("")
    }
}

fn (s: OsString) units16() -> List[U16] {
    match s {
        windows(units) => {
            return units
        }
        linux(data) => {
            var out: List[U16] = []
            for b in data.list() {
                out.push(widen(b))
            }
            return out
        }
    }
}

/// 传入零结尾接口前检查。
pub fn (s: OsString) has_zero() -> Bool {
    for n in s.units16() {
        if n == 0 {
            return true
        }
    }
    return false
}

fn (s: OsString) is_win() -> Bool {
    return match s {
        windows(_) => true
        linux(_) => false
    }
}

/// 原始前缀类型。
pub choice Prefix {
    plain
    disk
    share
    device
    verbatim
    verbatim_disk
    verbatim_share
}

/// 根和前缀分开，保留双点。
pub record Path {
    kind: Prefix
    prefix: OsString
    rooted: Bool
    absolute: Bool
    parts: List[OsString]
}

fn disk_at(data: List[U16], at: I64) -> Bool {
    if at + 1 >= data.len() or data[at + 1] != 58 {
        return false
    }
    const c = data[at]
    return (c >= 65 and c <= 90) or (c >= 97 and c <= 122)
}

fn edge(data: List[U16], start: I64, sep: U16) -> I64 {
    var i = start
    while i < data.len() and data[i] != sep {
        set i = i + 1
    }
    return i
}

fn piece(data: List[U16], start: I64, end: I64, win: Bool) -> OsString {
    var i = start
    if win {
        var out: List[U16] = []
        while i < end {
            out.push(data[i])
            set i = i + 1
        }
        return OsString.windows(out)
    }
    var bytes: List[U8] = []
    while i < end {
        bytes.push(narrow[U8](data[i]).unwrap_or(0))
        set i = i + 1
    }
    return OsString.linux(Bytes.of(bytes))
}

record ParsedPath {
    value: Path
    parent_end: Option[I64]
    physical_root: Bool
}

fn parse_path(raw: List[U16], win: Bool) -> ParsedPath {
    const n = raw.len()
    const exact = win and n >= 4 and raw[0] == 92 and raw[1] == 92 and raw[2] == 63 and raw[3] == 92
    var u: List[U16] = []
    var sep: U16 = 47
    if win {
        set sep = 92
    }
    for unit in raw {
        if win and not exact and unit == 47 {
            u.push(92)
        } else {
            u.push(unit)
        }
    }
    var i = 0
    var kind = Prefix.plain
    if win and disk_at(data: u, at: 0) {
        set kind = Prefix.disk
        set i = 2
    } else if win and n >= 2 and u[0] == 92 and u[1] == 92 {
        var server = 2
        if exact {
            if n >= 8 and u[4] == 85 and u[5] == 78 and u[6] == 67 and u[7] == 92 {
                set server = 8
            } else if disk_at(data: u, at: 4) and (n == 6 or u[6] == 92 or u[6] == 47) {
                // 逐字盘符允许紧随的根斜线。其后的正斜线保留为数据。
                set kind = Prefix.verbatim_disk
                set i = 6
                if i < n and u[i] == 47 {
                    set u[i] = 92
                }
            } else {
                set kind = Prefix.verbatim
                set i = edge(data: u, start: 4, sep: sep)
            }
        } else if n >= 4 and u[2] == 46 and u[3] == 92 {
            set kind = Prefix.device
            set i = edge(data: u, start: 4, sep: sep)
        }
        if i == 0 {
            const a = edge(data: u, start: server, sep: sep)
            if a > server and a < n {
                const b = edge(data: u, start: a + 1, sep: sep)
                if b > a + 1 {
                    set i = b
                    set kind = Prefix.share
                    if exact {
                        set kind = Prefix.verbatim_share
                    }
                }
            }
        }
    }
    const prefix = piece(data: raw, start: 0, end: i, win: win)
    const physical_root = i < n and u[i] == sep
    const root = physical_root or (kind != Prefix.plain and kind != Prefix.disk)
    // 记录原始分量边界，保留父路径内部的拼写，不保留末尾忽略的分隔符和单点。
    var previous_end = i
    if physical_root {
        set previous_end = i + 1
    }
    var parent_end: Option[I64] = none
    var parts: List[OsString] = []
    while i < n {
        if u[i] == sep {
            set i = i + 1
            continue
        }
        const end = edge(data: u, start: i, sep: sep)
        if exact or end != i + 1 or u[i] != 46 or (parts.is_empty() and not root) {
            // C:. 表示该盘当前目录，不能继续上溯。C:./a 的父路径仍保留 C:.。
            if not (kind == Prefix.disk and i == 2 and end == 3 and u[i] == 46) {
                set parent_end = some(previous_end)
            }
            set previous_end = end
            parts.push(piece(data: raw, start: i, end: end, win: win))
        }
        set i = end
    }
    const value = Path {
        kind: kind,
        prefix: prefix,
        rooted: root,
        absolute: root and (not win or kind != Prefix.plain),
        parts: parts,
    }
    return ParsedPath { value: value, parent_end: parent_end, physical_root: physical_root }
}

/// 分量视图，不解析链接或消除双点。
pub fn (s: OsString) path() -> Path {
    return parse_path(raw: s.units16(), win: s.is_win()).value
}

/// 从原始拼写截取上一级。单个相对分量的父路径存在且为空。
pub fn (s: OsString) parent() -> Option[OsString] {
    const raw = s.units16()
    const win = s.is_win()
    const end = parse_path(raw: raw, win: win).parent_end else {
        return none
    }
    return some(piece(data: raw, start: 0, end: end, win: win))
}

/// 只取末尾普通分量，不把单点和双点当成文件名。
pub fn (s: OsString) file_name() -> Option[OsString] {
    const parts = s.path().parts
    if parts.is_empty() {
        return none
    }
    const name = parts[parts.len() - 1]
    const units = name.units16()
    if units == [46] or units == [46, 46] {
        return none
    }
    return some(name)
}

fn (s: OsString) name_piece(suffix: Bool) -> Option[OsString] {
    const name = s.file_name() else {
        return none
    }
    const units = name.units16()
    var i = units.len() - 1
    while i > 0 and units[i] != 46 {
        set i = i - 1
    }
    if i == 0 {
        if suffix {
            return none
        }
        return some(name)
    }
    if suffix {
        return some(piece(data: units, start: i + 1, end: units.len(), win: s.is_win()))
    }
    return some(piece(data: units, start: 0, end: i, win: s.is_win()))
}

/// 去掉文件名最后一个非首位点及其后内容。
pub fn (s: OsString) file_stem() -> Option[OsString] {
    return s.name_piece(false)
}

/// 保留大小写。尾点产生空扩展名，只有开头一点时没有扩展名。
pub fn (s: OsString) extension() -> Option[OsString] {
    return s.name_piece(true)
}

fn verbatim_join(base: Path, tail: Path, physical_root: Bool) -> OsString {
    var parts = base.parts
    if tail.rooted {
        set parts = []
    }
    const dot = wide(".")
    const up = wide("..")
    for part in tail.parts {
        if part == up {
            if not parts.is_empty() {
                const last = parts[parts.len() - 1]
                if last != dot and last != up {
                    parts.pop()
                }
            }
        } else if part != dot {
            parts.push(part)
        }
    }
    var out = base.prefix.units16()
    if not parts.is_empty() or tail.rooted or physical_root {
        out.push(92)
    }
    var first = true
    for part in parts {
        if not first {
            out.push(92)
        }
        set first = false
        for u in part.units16() {
            out.push(u)
        }
    }
    return OsString.windows(out)
}

/// 同平台词法拼接。右侧可取代基准，结果不保证留在基准下。
pub fn (base: OsString) join(tail: OsString) -> Option[OsString] {
    const win = base.is_win()
    if win != tail.is_win() {
        return none
    }
    var out = base.units16()
    const units = tail.units16()
    if out.is_empty() {
        return some(tail)
    }
    if not win {
        if not units.is_empty() and units[0] == 47 {
            return some(tail)
        }
        if out[out.len() - 1] != 47 {
            out.push(47)
        }
        for unit in units {
            out.push(unit)
        }
        return some(piece(data: out, start: 0, end: out.len(), win: false))
    }
    const right = parse_path(raw: units, win: true).value
    if right.kind != Prefix.plain {
        return some(tail)
    }
    const parsed = parse_path(raw: out, win: true)
    const left = parsed.value
    if not units.is_empty() and (
        left.kind == Prefix.verbatim
        or left.kind == Prefix.verbatim_disk
        or left.kind == Prefix.verbatim_share
    ) {
        return some(verbatim_join(base: left, tail: right, physical_root: parsed.physical_root))
    }
    if right.rooted {
        set out = left.prefix.units16()
    } else {
        const end = out[out.len() - 1]
        if end != 92 and end != 47 and not (left.kind == Prefix.disk and out.len() == 2) {
            out.push(92)
        }
    }
    for unit in units {
        out.push(unit)
    }
    return some(OsString.windows(out))
}

/// 无法无损拼成路径列表的第一项，从零计数。
pub choice PathListError {
    wrong_platform(index: I64)
    separator(index: I64)
    quote(index: I64)
}

/// 目标平台必须明确，即使列表为空。无需环境授权。
pub fn join_paths(items: List[OsString], windows: Bool) -> Result[OsString, PathListError] {
    var out: List[U16] = []
    var index = 0
    var sep: U16 = 58
    if windows {
        set sep = 59
    }
    for item in items {
        if item.is_win() != windows {
            return err(PathListError.wrong_platform(index))
        }
        const units = item.units16()
        var quote = false
        for unit in units {
            if windows and unit == 34 {
                return err(PathListError.quote(index))
            }
            if unit == sep {
                if not windows {
                    return err(PathListError.separator(index))
                }
                set quote = true
            }
        }
        if index > 0 {
            out.push(sep)
        }
        if quote {
            out.push(34)
        }
        for unit in units {
            out.push(unit)
        }
        if quote {
            out.push(34)
        }
        set index = index + 1
    }
    return ok(piece(data: out, start: 0, end: out.len(), win: windows))
}

/// 保留首尾和相邻的空项。Windows 双引号切换分号的含义。
pub fn (s: OsString) split_paths() -> List[OsString] {
    const win = s.is_win()
    var sep: U16 = 58
    if win {
        set sep = 59
    }
    var out: List[OsString] = []
    var item: List[U16] = []
    var quoted = false
    for unit in s.units16() {
        if win and unit == 34 {
            set quoted = not quoted
        } else if unit == sep and not quoted {
            out.push(piece(data: item, start: 0, end: item.len(), win: win))
            set item = []
        } else {
            item.push(unit)
        }
    }
    out.push(piece(data: item, start: 0, end: item.len(), win: win))
    return out
}

/// 按完整分量去掉基准。成功的空列表与失败分开。
pub fn (target: OsString) strip_prefix(base: OsString) -> Option[List[OsString]] {
    const t = target.path()
    const b = base.path()
    if b.kind != t.kind or b.prefix != t.prefix or b.rooted != t.rooted or b.parts.len() > t.parts.len() {
        return none
    }
    var i = 0
    var out: List[OsString] = []
    for part in t.parts {
        if i < b.parts.len() {
            if part != b.parts[i] {
                return none
            }
        } else {
            out.push(part)
        }
        set i = i + 1
    }
    return some(out)
}

/// 授权环境项，none 表示确认缺失。
pub record Variable {
    name: OsString
    value: Option[OsString]
}

/// 同一启动快照的参数、工作目录与请求的变量。
pub record Snapshot {
    args: List[OsString]
    variables: List[Variable]
    cwd: OsString
}

/// 环境信息只通过已授权的提供方读取。
pub interface Environment @1 {
    fn snapshot(names: List[OsString]) -> Result[Snapshot, system.SystemErr]
    fn directory(name: String) -> Result[OsString, system.SystemErr]
    fn version() -> Result[String, system.SystemErr]
}

/// 从同一根的基准目录到目标的相对分量。拒绝无法静态倒退的双点基准。
pub fn (target: OsString) relative_to(base: OsString) -> Option[List[OsString]] {
    const t = target.path()
    const b = base.path()
    if b.kind != t.kind or b.prefix != t.prefix or b.rooted != t.rooted {
        return none
    }
    if t.kind != Prefix.plain and t.kind != Prefix.disk and t.kind != Prefix.share {
        return none
    }
    var up = OsString.linux("..".bytes())
    var dot = OsString.linux(".".bytes())
    if target.is_win() {
        set up = wide("..")
        set dot = wide(".")
    }
    var i = 0
    var j = 0
    if b.parts.get(0) == some(dot) {
        set i = 1
    }
    if t.parts.get(0) == some(dot) {
        set j = 1
    }
    while i < b.parts.len() and j < t.parts.len() and b.parts[i] == t.parts[j] {
        set i = i + 1
        set j = j + 1
    }
    var out: List[OsString] = []
    while i < b.parts.len() {
        if b.parts[i] == up {
            return none
        }
        out.push(up)
        set i = i + 1
    }
    while j < t.parts.len() {
        out.push(t.parts[j])
        set j = j + 1
    }
    return some(out)
}

/// 一个原始目录项。序列为空表示授权根，不能用来打开普通文件。
pub record Relative {
    names: List[OsString]
}

/// 仅做词法预检。不可代替宿主的逐段核权和对象身份验证。
pub fn (path: Relative) valid(windows: Bool) -> Bool {
    for name in path.names {
        if name.is_win() != windows or name.has_zero() {
            return false
        }
        const units = name.units16()
        if units.len() == 0 or units == [46] or units == [46, 46] {
            return false
        }
        for unit in units {
            if unit == 47 or (windows and (unit == 92 or unit == 58)) {
                return false
            }
        }
        if windows and (units[units.len() - 1] == 46 or units[units.len() - 1] == 32) {
            return false
        }
    }
    return true
}

/// 已放行的单个文件、目录内相对文件，或在指定目录创建独占临时对象。
pub choice FileTarget {
    single
    child(path: Relative)
    temporary(parent: Relative)
}

/// 追加不允许按位置写，不能由先定位再写模拟。
pub choice Access {
    read
    update
    append
}

/// 打开已有文件、原子独占创建、已有则打开、截短已有文件。
pub choice Creation {
    existing
    exclusive
    open_or_create
    truncate
}

/// 稀疏创建是必需条件。无法保证时应在创建前拒绝。
pub record OpenOptions {
    target: FileTarget
    access: Access
    creation: Creation
    sparse: Bool
}

/// 对选项做纯值检查。权限、保留名、链接、文件系统支持仍由提供方核实。
pub fn (o: OpenOptions) valid(windows: Bool) -> Bool {
    if o.access == Access.read and o.creation != Creation.existing {
        return false
    }
    if o.creation == Creation.truncate and o.access != Access.update {
        return false
    }
    if o.sparse and o.creation != Creation.exclusive {
        return false
    }
    return match o.target {
        single => o.creation == Creation.existing
        child(path) => path.names.len() > 0 and path.valid(windows)
        temporary(parent) => o.access == Access.update and o.creation == Creation.exclusive and parent.valid(
            windows,
        )
    }
}

/// 文件身份在同一文件系统和对象存活期内比较，不能用于取得权限。
pub record FileIdentity {
    volume: Bytes
    object: Bytes
}

/// 不跟随链接时观察到的项目类型。
pub choice NodeKind {
    regular
    directory
    symbolic
    reparse
    other
}

/// 不支持或未得到的字段保持 none。
pub record Metadata {
    kind: NodeKind
    identity: Option[FileIdentity]
    length: Option[I64]
    modified: Option[time.Instant]
    created: Option[time.Instant]
    mode: Option[U32]
    links: Option[I64]
    sparse: Option[Bool]
}

/// 原始名称与枚举时的元数据。需要当前信息时重新查询。
pub record DirectoryEntry {
    name: OsString
    info: Metadata
}

/// 非阻塞的整文件锁。
pub choice FileLock {
    shared
    exclusive
}

/// 同步内容或同时同步元数据。
pub choice Sync {
    data_only
    full
}

/// 分开报告目录项可见和同步成功。不能保证原子替换时禁止降级为复制覆盖。
pub record Publication {
    visible: Option[Bool]
    file_synced: Bool
    directory_synced: Bool
    backup_created: Option[Bool]
}

/// 失败不保证目标未变。未知可见性不得填 false。
pub record PublishFailure {
    cause: system.SystemErr
    evidence: Publication
}

/// 发布临时文件。指定备份时绝不覆盖已有备份。
pub record Replacement {
    destination: Relative
    backup: Option[Relative]
    durable: Bool
}

/// 按已打开对象持有的文件资源。
pub distinct FileId = I64

/// 所有写入进度均按实际完成字节数报告。
pub interface Files @1 resource {
    fn open(options: OpenOptions) -> Result[FileId, system.SystemErr] uses fire
    fn metadata(id: FileId) -> Result[Metadata, system.SystemErr]
    fn read(id: FileId, len: I64) -> Result[system.ReadChunk, system.SystemErr]
    fn read_at(id: FileId, start: I64, len: I64) -> Result[system.ReadChunk, system.SystemErr]
    fn seek(id: FileId, origin: io.SeekFrom) -> Result[I64, system.SystemErr]
    fn write(id: FileId, data: Bytes) -> Result[I64, system.SystemErr] uses fire
    fn write_at(id: FileId, start: I64, data: Bytes) -> Result[I64, system.SystemErr] uses fire
    fn resize(id: FileId, length: I64) -> Result[Unit, system.SystemErr] uses fire
    fn sync(id: FileId, level: Sync) -> Result[Unit, system.SystemErr] uses fire
    fn try_lock(id: FileId, mode: FileLock) -> Result[Unit, system.SystemErr] uses fire
    fn unlock(id: FileId) -> Result[Unit, system.SystemErr] uses fire
    fn publish(id: FileId, request: Replacement) -> Result[Publication, PublishFailure] uses fire
    fn close(id: FileId)
}

/// 平台专属权限不能互相替代。
pub choice Permissions {
    unix_mode(bits: U32)
    windows_dacl(descriptor: Bytes)
}

/// 目录操作不跟随链接。读取链接正文不等于放行链接目标。
pub interface Directory @1 {
    fn entries(path: Relative) -> Result[List[DirectoryEntry], system.SystemErr]
    fn metadata(path: Relative) -> Result[Metadata, system.SystemErr]
    fn link_target(path: Relative) -> Result[OsString, system.SystemErr]
    fn make(path: Relative) -> Result[Unit, system.SystemErr] uses fire
    fn copy_file(
        source: Relative,
        destination: Relative,
    ) -> Result[Unit, system.SystemErr] uses fire
    fn rename(source: Relative, destination: Relative) -> Result[Unit, system.SystemErr] uses fire
    fn hard_link(
        source: Relative,
        destination: Relative,
    ) -> Result[Unit, system.SystemErr] uses fire
    fn symbolic_link(
        source: Relative,
        destination: Relative,
    ) -> Result[Unit, system.SystemErr] uses fire
    fn permissions(path: Relative) -> Result[Permissions, system.SystemErr]
    fn set_permissions(
        path: Relative,
        value: Permissions,
    ) -> Result[Unit, system.SystemErr] uses fire
    fn recycle(path: Relative) -> Result[Unit, system.SystemErr] uses fire
    fn delete_permanently(path: Relative) -> Result[Unit, system.SystemErr] uses fire
    fn sync(path: Relative) -> Result[Unit, system.SystemErr] uses fire
}

/// 单次观察的目录快照。complete 为假时不能用缺少的条目推断删除。
pub record Listing {
    root: FileIdentity
    epoch: Bytes
    sequence: I64
    windows: Bool
    complete: Bool
    entries: List[DirectoryEntry]
}

/// 事件只使快照失效。时间为本次观察所用的单调毫秒。
pub choice Hint {
    changed(sequence: I64, tick: I64)
    overflow
    invalidated
    cancelled
    timeout
}

/// 先开始接收变化，再取得同代快照。
pub distinct WatchId = I64

/// 单次调用持有一个有界目录观察。超时不撤销观察。
pub interface Changes @1 resource {
    fn open(path: Relative, capacity: I64) -> Result[WatchId, system.SystemErr]
    fn now_ms(id: WatchId) -> Result[I64, system.SystemErr]
    fn snapshot(id: WatchId) -> Result[Listing, system.SystemErr]
    fn next(id: WatchId, timeout_ms: I64) -> Result[Hint, system.SystemErr]
    fn close(id: WatchId)
}

/// 跨批次只保留已观察到的最后序号与去抖截止。
pub record Pending {
    sequence: I64
    first_ms: Option[I64]
    last_ms: Option[I64]
}

/// 调用方决定何时等待、重扫、报告冲突或停止。
pub choice Decision {
    idle
    delay(until_ms: I64, pending: Pending)
    rescan
    conflict
    stopped
}

/// 合并相邻事件，静默 50 毫秒或累计 500 毫秒后重扫。序号不连续时立即重扫。
pub fn (p: Pending) decide(hint: Hint, now_ms: I64) -> Decision {
    var seq = p.sequence
    var first = p.first_ms
    var last = p.last_ms
    match hint {
        cancelled => {
            return Decision.stopped
        }
        invalidated => {
            return Decision.conflict
        }
        overflow => {
            return Decision.rescan
        }
        timeout => {}
        changed(n, tick) => {
            if first.is_none() != last.is_none() or first.unwrap_or(
                0,
            ) < 0 or first.unwrap_or(0) > last.unwrap_or(0) {
                return Decision.rescan
            }
            if seq < 0 or seq == 9223372036854775807 or n != seq + 1 {
                return Decision.rescan
            }
            if tick < 0 or tick > now_ms or tick < last.unwrap_or(0) {
                return Decision.rescan
            }
            if not last.is_none() and tick - last.unwrap_or(0) >= 50 {
                return Decision.rescan
            }
            if first.is_none() {
                set first = some(tick)
            }
            set last = some(tick)
            set seq = n
        }
    }
    if now_ms < 0 or seq < 0 or first.is_none() != last.is_none() {
        return Decision.rescan
    }
    const start = first else {
        return Decision.idle
    }
    const end = last.unwrap_or(-1)
    if start < 0 or end < start or end > now_ms or end > 9223372036854775757 {
        return Decision.rescan
    }
    var due = end + 50
    if start <= 9223372036854775307 and start + 500 < due {
        set due = start + 500
    }
    if now_ms >= due {
        return Decision.rescan
    }
    return Decision.delay(
        until_ms: due,
        pending: Pending { sequence: seq, first_ms: first, last_ms: last },
    )
}

/// 按原始名比较，绝不自动删除或覆盖。身份缺失的同名项单独报告。
pub record Delta {
    added: List[OsString]
    missing: List[OsString]
    modified: List[OsString]
    conflicts: List[OsString]
}

/// 只在快照完整、同根且可比较时才计算差异。
pub choice ScanError {
    root_changed
    incomplete
    stale
    invalid
}

fn (s: OsString) key_bytes() -> String {
    match s {
        linux(data) => {
            return encode.hex(data)
        }
        windows(units) => {
            var raw: List[U8] = []
            for u in units {
                raw.push(narrow[U8](u % 256).unwrap_or(0))
                raw.push(narrow[U8](u / 256).unwrap_or(0))
            }
            return encode.hex(Bytes.of(raw))
        }
    }
}

fn (s: Listing) index() -> Result[Map[String, I64], ScanError] {
    if not s.complete {
        return err(ScanError.incomplete)
    }
    if s.sequence < 0 or s.epoch.len() == 0 or s.root.volume.len() == 0 or s.root.object.len() == 0 {
        return err(ScanError.invalid)
    }
    var positions: Map[String, I64] = Map.new()
    for i in 0..s.entries.len() {
        const name = s.entries[i].name
        const path = Relative { names: [name] }
        match s.entries[i].info.identity {
            some(identity) => {
                if identity.volume.len() == 0 or identity.object.len() == 0 {
                    return err(ScanError.invalid)
                }
            }
            none => {}
        }
        const key = name.key_bytes()
        if not path.valid(s.windows) or positions.contains(key) {
            return err(ScanError.invalid)
        }
        positions.insert(key: key, value: i)
    }
    return ok(positions)
}

/// 两次完整枚举的差异。跨观察期不比较序号，不能据此推断期间所有事件。
pub fn (before: Listing) compare(newer: Listing) -> Result[Delta, ScanError] {
    if before.windows != newer.windows or before.root != newer.root {
        return err(ScanError.root_changed)
    }
    const old = before.index()?
    const current = newer.index()?
    if before.epoch == newer.epoch and newer.sequence < before.sequence {
        return err(ScanError.stale)
    }
    var added: List[OsString] = []
    var missing: List[OsString] = []
    var modified: List[OsString] = []
    var conflicts: List[OsString] = []
    for entry in before.entries {
        if not current.contains(entry.name.key_bytes()) {
            missing.push(entry.name)
        }
    }
    for entry in newer.entries {
        const pos = old.get(entry.name.key_bytes()) else {
            added.push(entry.name)
            continue
        }
        const prior = before.entries[pos].info
        if prior.identity.is_none() or prior.identity != entry.info.identity or prior.kind != entry.info.kind {
            conflicts.push(entry.name)
        } else if prior != entry.info {
            modified.push(entry.name)
        }
    }
    return ok(Delta { added: added, missing: missing, modified: modified, conflicts: conflicts })
}

/// 由宿主创建标准管道，或带初始尺寸的伪终端。
pub choice Transport {
    pipes
    pty(size: system.TerminalSize)
}

/// 单进程、尽量管理进程组、必须保证整树受控。
pub choice Containment {
    child
    group
    strict_tree
}

/// 用户只给参数，不指定程序路径。目录键由提供方按本次调用核权。
pub record Spawn {
    args: List[OsString]
    environment: List[Variable]
    directory_key: Option[String]
    transport: Transport
    containment: Containment
    limit: Duration
    capacity: I64
}

/// 每路只保留指定容量，超出时继续排水并记录截断。
pub fn (request: Spawn) valid(windows: Bool) -> Bool {
    if request.capacity <= 0 or request.capacity > 4194304 or time.to_ns(request.limit) <= 0 {
        return false
    }
    if request.directory_key == some("") {
        return false
    }
    for arg in request.args {
        if arg.is_win() != windows or arg.has_zero() {
            return false
        }
    }
    var seen: Map[String, Bool] = Map.new()
    for variable in request.environment {
        const name = variable.name
        if name.is_win() != windows or name.has_zero() {
            return false
        }
        const units = name.units16()
        if units.len() == 0 {
            return false
        }
        for unit in units {
            if unit == 61 {
                return false
            }
        }
        const key = name.key_bytes()
        if seen.contains(key) {
            return false
        }
        seen.insert(key: key, value: true)
        match variable.value {
            some(value) => {
                if value.is_win() != windows or value.has_zero() {
                    return false
                }
            }
            none => {}
        }
    }
    return match request.transport {
        pipes => true
        pty(size) => size.columns > 0 and size.columns <= 32767 and size.rows > 0 and size.rows <= 32767
    }
}

/// pid 仅作观测，不作为信号或停止的目标凭据。
pub record ChildInfo {
    pid: I64
    containment: Containment
    transport: Transport
}

/// 终端输出合并，管道分开。超时不表示 EOF。
pub choice Channel {
    stdout
    stderr
    terminal
}

/// 暂无数据、永久结束和非空数据分开。
pub choice PipeRead {
    chunk(data: Bytes)
    timeout
    eof(truncated: Bool)
}

/// 报告首次启动停止流程的原因，不从退出结果推断。
pub choice StopReason {
    requested
    deadline
    revoked
    cancelled
    released
    failed
}

/// 退出与两路输出状态分别记录。
pub record Completion {
    status: system.ExitStatus
    reason: Option[StopReason]
    out_cut: Bool
    err_cut: Bool
}

/// 请求只针对本次打开的对象，不能传入系统 PID。
pub choice Signal {
    interrupt
    terminate
    suspend
    resume
}

/// 只允许向已核权的子进程或受管组请求。
pub choice Recipient {
    child
    group
}

/// 当前调用的受管会话。
pub distinct SessionId = I64

/// open 执行一次 spawn。等待超时返回 none，进程仍可继续运行。
pub interface Sessions @1 resource {
    fn open(request: Spawn) -> Result[SessionId, system.ProcessFailure] uses fire
    fn info(id: SessionId) -> Result[ChildInfo, system.SystemErr]
    fn write(id: SessionId, data: Bytes) -> Result[I64, system.SystemErr] uses fire
    fn close_input(id: SessionId) -> Result[Unit, system.SystemErr] uses fire
    fn read(
        id: SessionId,
        channel: Channel,
        len: I64,
        timeout_ms: I64,
    ) -> Result[PipeRead, system.SystemErr]
    fn resize(id: SessionId, size: system.TerminalSize) -> Result[Unit, system.SystemErr] uses fire
    fn send_signal(
        id: SessionId,
        signal: Signal,
        recipient: Recipient,
    ) -> Result[Unit, system.SystemErr] uses fire
    fn stop(id: SessionId) -> Result[Unit, system.SystemErr] uses fire
    fn join(id: SessionId, timeout_ms: I64) -> Result[Option[Completion], system.SystemErr]
    fn close(id: SessionId)
}

use std.encode
use std.hash
use std.json
use std.os

/// 支持的成品目标。与构建机平台分别记录。
pub choice Platform {
    windows_x64
    linux_x64
}

/// 工具只能由宿主清单指定，禁止在当前目录猜工具名。
pub record Tool {
    name: String
    version: String
    host: Platform
    target: Platform
    location: os.OsString
    digest: Bytes
}

/// 仅从已核实的候选中选择唯一匹配项，重名歧义时拒绝。
pub fn locate(
    tools: List[Tool],
    name: String,
    version: String,
    host: Platform,
    target: Platform,
) -> Option[Tool] {
    if name.trim().is_empty() or version.trim().is_empty() {
        return none
    }
    var found: Option[Tool] = none
    for binary in tools {
        if binary.name == name and binary.version == version and binary.host == host and binary.target == target {
            const win = match binary.location {
                windows(_) => true
                linux(_) => false
            }
            if found.is_some() or win != (host == Platform.windows_x64) or binary.location.has_zero() or binary.digest.len() != 32 {
                return none
            }
            const path = binary.location.path()
            const relative = os.Relative { names: path.parts }
            if not path.absolute or path.parts.len() == 0 or not relative.valid(win) {
                return none
            }
            set found = some(binary)
        }
    }
    return found
}

/// 应用和工具链只允许各自的入口及依赖。
pub choice Bundle {
    application
    toolchain
}

/// 普通文件的角色。归档不允许链接、脚本钩子或特殊节点。
pub choice Kind {
    executable
    compiler_tool
    library
    asset
}

/// 文件的归档预算与锁定内容。
pub record Entry {
    name: String
    kind: Kind
    packed: I64
    expanded: I64
    digest: Bytes
}

/// 系统依赖不从归档取。内置依赖按完整归档名核对。
pub choice Dependency {
    provided(name: String, version: String)
    bundled(name: String, digest: Bytes)
}

/// 由应用外部策略确定，不能由归档自行提高。
pub record Limits {
    count: I64
    packed: I64
    expanded: I64
    single: I64
}

/// 两种成品共用的离线清单。
pub record Manifest {
    format: I64
    product: String
    version: String
    target: Platform
    bundle: Bundle
    entry: String
    files: List[Entry]
    dependencies: List[Dependency]
}

/// 可定位的拒绝原因。
pub choice Problem {
    invalid
    wrong_platform
    too_large
    invalid_name
    collision
    wrong_kind
    missing_entry
    dependency
}

fn portable(part: String) -> Bool {
    if part.is_empty() or part.starts_with(".") or part.ends_with(".") or part.bytes().len() > 100 {
        return false
    }
    for ch in part.chars() {
        if not "abcdefghijklmnopqrstuvwxyz0123456789_-.".contains("\{ch}") {
            return false
        }
    }
    const stem = part.split(sep: ".")[0]
    return not " con prn aux nul com1 com2 com3 com4 com5 com6 com7 com8 com9 lpt1 lpt2 lpt3 lpt4 lpt5 lpt6 lpt7 lpt8 lpt9 ".contains(
        " \{stem} ",
    )
}

/// 核对平台、路径前缀、入口和所有库的锁定关系。解包仍须逐项再验。
pub fn (m: Manifest) validate(
    target: Platform,
    bundle: Bundle,
    limits: Limits,
) -> Result[Unit, Problem] {
    if m.format != 1 or not portable(m.product) or not portable(m.version) {
        return err(Problem.invalid)
    }
    if m.target != target or m.bundle != bundle {
        return err(Problem.wrong_platform)
    }
    if limits.count <= 0 or limits.packed <= 0 or limits.expanded <= 0 or limits.single <= 0 or m.files.len() > limits.count or m.dependencies.len() > limits.count {
        return err(Problem.too_large)
    }
    var packed = limits.packed
    var expanded = limits.expanded
    var files: Map[String, Bool] = Map.new()
    var dirs: Map[String, Bool] = Map.new()
    var libs: Map[String, Bytes] = Map.new()
    var entry = false
    for f in m.files {
        if f.packed < 0 or f.expanded < 0 or f.expanded > limits.single or f.packed > packed or f.expanded > expanded {
            return err(Problem.too_large)
        }
        set packed = packed - f.packed
        set expanded = expanded - f.expanded
        if f.digest.len() != 32 or f.name.is_empty() or f.name.bytes().len() > 240 {
            return err(Problem.invalid)
        }
        if files.contains(f.name) or dirs.contains(f.name) {
            return err(Problem.collision)
        }
        var prefix = ""
        for part in f.name.split(sep: "/") {
            if not portable(part) {
                return err(Problem.invalid_name)
            }
            if prefix.is_empty() {
                set prefix = part
            } else {
                if files.contains(prefix) {
                    return err(Problem.collision)
                }
                dirs.insert(key: prefix, value: true)
                set prefix = "\{prefix}/\{part}"
            }
        }
        if prefix != f.name {
            return err(Problem.invalid_name)
        }
        files.insert(key: f.name, value: true)
        const main = f.kind == Kind.executable or f.kind == Kind.compiler_tool
        if main and (
            f.expanded == 0
            or (f.kind == Kind.compiler_tool) != (bundle == Bundle.toolchain)
        ) {
            return err(Problem.wrong_kind)
        }
        if f.name == m.entry and main {
            set entry = true
        }
        if f.kind == Kind.library {
            if f.expanded == 0 {
                return err(Problem.invalid)
            }
            libs.insert(key: f.name, value: f.digest)
        }
    }
    if not entry {
        return err(Problem.missing_entry)
    }
    var locked: Map[String, Bool] = Map.new()
    var count = 0
    for dependency in m.dependencies {
        match dependency {
            provided(name, version) => {
                if not portable(name) or not portable(
                    version,
                ) or files.contains(name) or locked.contains(name) {
                    return err(Problem.dependency)
                }
                locked.insert(key: name, value: true)
            }
            bundled(name, digest) => {
                if libs.get(name) != some(digest) or locked.contains(name) {
                    return err(Problem.dependency)
                }
                locked.insert(key: name, value: true)
                set count = count + 1
            }
        }
    }
    if count != libs.len() {
        return err(Problem.dependency)
    }
    return ok(())
}

/// 单文件应用的一个成员。按文件顺序逐 MiB 记录 SHA-256，最后一段可不足一块。
pub record Member {
    path: String
    size: I64
    checks: List[String]
}

/// 单文件应用允许线名中的大写字母，冲突检测按小写进行。
pub fn member_path(path: String) -> Bool {
    if path.is_empty() or path.starts_with("/") or path.ends_with("/") or path.contains(
        "//",
    ) or path.bytes().len() > 240 {
        return false
    }
    for part in path.split("/") {
        if not portable(part.lower()) {
            return false
        }
        for c in part.chars() {
            if not "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-.".contains(
                "\{c}",
            ) {
                return false
            }
        }
    }
    return true
}

/// 产生一个非空块的校验值。长度和分块边界仍由清单与引导程序核验。
pub fn checksum(block: Bytes) -> String {
    return encode.hex(hash.sha256(block))
}

/// 内容已在内存时使用与流式读取相同的分块规则。
pub fn member(path: String, data: Bytes) -> Member {
    var checks: List[String] = []
    var offset = 0
    while offset < data.len() {
        var end = offset + 1048576
        if end > data.len() {
            set end = data.len()
        }
        checks.push(checksum(data.slice(start: offset, end: end)))
        set offset = end
    }
    return Member { path: path, size: data.len(), checks: checks }
}

/// 核对可启动模板、成员树和校验值后封口。完整性检查不授予发布者信任。
pub fn trailer(template: String, members: List[Member]) -> Result[String, String] {
    if members.len() < 2 or members.len() > 4096 or members[0].path != template or members[0].size <= 0 {
        return err("a single-file app has no launch template, or too many members")
    }
    var files: Map[String, Bool] = Map.new()
    var dirs: Map[String, Bool] = Map.new()
    var left = 536870912
    for item in members {
        if item.size < 0 or item.size > left or item.checks.len() != (
            item.size
            + 1048575
        ) / 1048576 {
            return err("invalid length or chunks of release file: \{item.path}")
        }
        set left = left - item.size
        for check in item.checks {
            if check.bytes().len() != 64 or check != check.lower() or encode.from_hex(
                check,
            ).is_none() {
                return err("invalid checksum of release file: \{item.path}")
            }
        }
        if not member_path(item.path) {
            return err("invalid release path: \{item.path}")
        }
        const key = item.path.lower()
        if files.contains(key) or dirs.contains(key) {
            return err("release paths clash: \{item.path}")
        }
        var prefix = ""
        for part in key.split("/") {
            if prefix.is_empty() {
                set prefix = part
            } else {
                if files.contains(prefix) {
                    return err("a release file clashes with a directory: \{item.path}")
                }
                dirs.insert(key: prefix, value: true)
                set prefix = "\{prefix}/\{part}"
            }
        }
        files.insert(key: key, value: true)
    }
    const index = json.encode(members)
    const length = index.bytes().len()
    if length > 1048576 {
        return err("the release manifest is larger than 1 MiB")
    }
    return ok("\{index}\n\{length}XLOOMPK1")
}

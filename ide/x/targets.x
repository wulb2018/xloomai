use std.os
use std.text
use std.release

/// 发布包指定的目标与受信工具清单。只从宿主配置读取。
pub record Kit {
    host: release.Platform
    target: release.Platform
    version: String
    tools: List[release.Tool]
    containment: os.Containment
}

/// 启动计划不携带授权。运行前必须核对宿主实际放行的程序身份。
pub record Launch {
    program: release.Tool
    request: os.Spawn
}

fn (kit: Kit) windows() -> Bool {
    return kit.host == release.Platform.windows_x64
}

fn (kit: Kit) native_text(value: String) -> os.OsString {
    if kit.windows() {
        return os.wide(value)
    }
    return os.OsString.linux(value.bytes())
}

/// 仅处理绝对磁盘路径或 Linux 根路径，不对用户选择做有损文本转换。
fn (kit: Kit) absolute(location: os.OsString) -> Bool {
    const path = location.path()
    if not path.absolute or location.has_zero() {
        return false
    }
    if kit.windows() and path.kind != os.Prefix.disk {
        return false
    }
    if not kit.windows() and path.kind != os.Prefix.plain {
        return false
    }
    const parts = os.Relative { names: path.parts }
    return parts.valid(kit.windows())
}

/// 程序与镜像从两个来源取得，工作目录中的同名文件不能选择宿主。
pub fn (kit: Kit) preview(
    root: os.OsString,
    images: List[os.OsString],
    state: Option[os.OsString],
) -> Option[Launch] {
    if kit.containment == os.Containment.child or kit.host != kit.target or not kit.absolute(
        root,
    ) or images.len() == 0 {
        return none
    }
    const program = release.locate(
        tools: kit.tools,
        name: "xhost",
        version: kit.version,
        host: kit.host,
        target: kit.host,
    ) else {
        return none
    }
    if images.len() > 4093 {
        return none
    }
    var args = [kit.native_text("--control")]
    match state {
        some(path) => {
            if not kit.absolute(path) or path.path().parts.len() == 0 {
                return none
            }
            args.push(kit.native_text("--state"))
            args.push(path)
        }
        none => {}
    }
    for image in images {
        const tail = image.strip_prefix(root) else {
            return none
        }
        if not kit.absolute(image) or tail.len() == 0 {
            return none
        }
        if not image_name(tail[tail.len() - 1]) {
            return none
        }
        args.push(image)
    }
    const request = os.Spawn {
        args: args,
        environment: [],
        directory_key: none,
        transport: os.Transport.pipes,
        containment: kit.containment,
        limit: 30min,
        capacity: 1048576,
    }
    if not request.valid(kit.windows()) {
        return none
    }
    return some(Launch { program: program, request: request })
}

/// 只向发行包写入可执行名称，不添加工具链。
pub fn (kit: Kit) executable(stem: String) -> Option[String] {
    return artifact_name(target: kit.target, stem: stem)
}

// Windows 将扩展名前的设备名也当成保留名。路径预检不替代宿主核权。
fn windows_name(item: String) -> Bool {
    if item.is_empty() or item.trim() != item or item.ends_with(".") {
        return false
    }
    for c in item.chars() {
        if text.code(c) < 32 or "\\/:*?\u{22}<>|\u{fffd}".contains("\{c}") {
            return false
        }
    }
    const base = item.lower().split(".")[0].trim()
    if ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(base) {
        return false
    }
    if base.starts_with("com") or base.starts_with("lpt") {
        const rest = base.chars().skip(3)
        return rest.len() != 1 or not "123456789¹²³".contains("\{rest[0]}")
    }
    return true
}

// 来自模型的桌面资源只认本机磁盘。保留原分量，不能在授权前折叠重复分隔符、点或双点。
fn disk_parts(path: String) -> Option[List[String]] {
    const raw = os.wide(path)
    const parsed = raw.path()
    if not parsed.absolute or parsed.kind != os.Prefix.disk or parsed.parts.is_empty() {
        return none
    }
    const words = path.split("/").skip(1)
    if words.len() != parsed.parts.len() or not os.Relative { names: parsed.parts }.valid(true) {
        return none
    }
    if not words.all(|item| not item.starts_with(".") and windows_name(item)) {
        return none
    }
    return some(words)
}

fn artifact_name(target: release.Platform, stem: String) -> Option[String] {
    if stem.trim() != stem or stem.is_empty() or stem.starts_with(
        ".",
    ) or stem.ends_with(".") or stem.lower().ends_with(
        ".exe",
    ) {
        return none
    }
    for ch in stem.chars() {
        if "\\/:*?\u{22}<>|\r\n\t\u{0}".contains("\{ch}") {
            return none
        }
    }
    if target == release.Platform.windows_x64 {
        if not windows_name(stem) {
            return none
        }
        return some("\{stem}.exe")
    }
    return some(stem)
}

fn image_name(name: os.OsString) -> Bool {
    match name {
        windows(units) => {
            const n = units.len()
            return n > 3 and units[0] != 46 and units[n - 3] == 46 and units[n - 2] == 120 and units[n - 1] == 115
        }
        linux(data) => {
            const n = data.len()
            return n > 3 and data.get(0).unwrap_or(0) != 46 and data.slice(
                start: n - 3,
                end: n,
            ) == ".xs".bytes()
        }
    }
}

/// 供桌面启动器和 X 主控共同定位。输入只使用本机安装目录，不查当前项目或 PATH。
pub record Installation {
    host: String
    compiler: String
    guide: String
    studio: String
    builder: String
    timer: String
    configuration: String
}

const image_edition = "zh-CN"

fn image_path(bin: String, file: String) -> String {
    if image_edition.starts_with("zh") {
        return "\{bin}/\{file}"
    }
    return "\{bin}/\{image_edition}/\{file}"
}

fn installation(bin: String) -> Result[Installation, String] {
    const platform = installed_platform(bin)?
    const packaged = desktop_files(target: platform, english: false)?
    for file in [
        "xide.Studio.xs",
        "xide.StudioBuild.xs",
        "xide.TimerView.xs",
        "controller.Configuration.xs",
        "controller.Editor.xs",
        "guide/SKILL.md",
    ] {
        if not packaged.contains(file) {
            return err("发行清单缺少 \{file}。")
        }
    }
    return ok(Installation {
        host: installed_host(bin)?,
        compiler: installed_tool(bin: bin, stem: "x")?,
        guide: "\{bin}/guide",
        studio: image_path(bin: bin, file: "xide.Studio.xs"),
        builder: image_path(bin: bin, file: "xide.StudioBuild.xs"),
        timer: image_path(bin: bin, file: "xide.TimerView.xs"),
        configuration: image_path(bin: bin, file: "controller.Configuration.xs"),
    })
}

// 兼容 Folder.place 的文本入口。只接受宿主放行的 kit 位置，不从工具请求取目录。
// 非文本位置不能经此入口往返，留给原始单元启动计划。
fn installed_platform(bin: String) -> Result[release.Platform, String] {
    if bin.is_empty() or bin.contains("\u{0}") or bin.contains("\u{fffd}") {
        return err("工具或数据目录无法无损表示，请更换目录。")
    }
    if bin.starts_with("/") {
        const path = os.OsString.linux(bin.bytes()).path()
        if path.absolute and path.parts.len() > 0 and os.Relative {
            names: path.parts,
        }.valid(false) {
            return ok(release.Platform.linux_x64)
        }
    } else {
        const path = os.wide(bin).path()
        if path.absolute and (
            path.kind == os.Prefix.disk
            or path.kind == os.Prefix.share
        ) and path.parts.len() > 0 and os.Relative { names: path.parts }.valid(true) {
            return ok(release.Platform.windows_x64)
        }
    }
    return err("需要宿主提供有效的工具或数据目录。")
}

// 在追加文件名之前核对各根目录。空的 place 不能被误作 Linux 根目录。
fn check_roots(bin: String, folder: String, home: String) -> Result[Unit, String] {
    const platform = installed_platform(bin)?
    if installed_platform(folder)? != platform or installed_platform(home)? != platform {
        return err("镜像或数据目录与工具所在系统不一致。")
    }
    return ok(())
}

fn installed_host(bin: String) -> Result[String, String] {
    return installed_tool(bin: bin, stem: "xhost")
}

fn installed_tool(bin: String, stem: String) -> Result[String, String] {
    const platform = installed_platform(bin)?
    const file = artifact_name(target: platform, stem: stem) else {
        return err("无法确定宿主程序名。")
    }
    return ok("\{bin}/\{file}")
}

fn windows_export(platform: release.Platform) -> Bool {
    return platform == release.Platform.windows_x64
}

// 首项必须是可启动的模板。生成目标文件名不代表已有对应平台的启动器。
fn desktop_files(target: release.Platform, english: Bool) -> Result[List[String], String] {
    var files: List[String] = []
    for stem in ["xstudio", "xhost", "x", "xtest", "x-dictate", "x-document", "x-capture"] {
        const file = artifact_name(target: target, stem: stem) else {
            return err("无法确定工具文件名。")
        }
        files.push(file)
    }
    for line in [
        "xide.Studio",
        "xide.StudioBuild",
        "xide.Settings",
        "xide.TimerView",
        "xide.Documents",
        "xide.Program",
        "xide.Pdf",
        "controller.Configuration",
        "controller.Editor",
        "controller.Dictate",
    ] {
        files.push("\{line}.xs")
        files.push("\{line}.tools.json")
        if english {
            files.push("en/\{line}.xs")
            files.push("en/\{line}.tools.json")
        }
    }
    files.push("guide/SKILL.md")
    return ok(files)
}

fn schema_path(image: String) -> Result[String, String] {
    if not image.ends_with(".xs") or not release.member_path(image) {
        return err("应用镜像路径无效。")
    }
    const stem = text.slice(s: image, start: 0, end: image.chars().len() - 3)
    return ok("\{stem}.tools.json")
}

use std.fs
use std.process
use std.json

// 设置线只保留路由和本窗口的非秘密绑定。正文、附件、密钥和启动路径不进入启动记录。
record StudioOrigin {
    revision: I64
    generation: String
    model: String
    provider: String
    authority: String
    keyed: Bool
}

record StudioAttempt {
    serial: I64
    origin: StudioOrigin
    building: Bool
    target: DesktopInput
}

choice StudioOpening {
    installed(serial: I64)
    assemble(serial: I64, timeout_ms: I64, message: String)
}

choice StudioContinuation {
    activate_private(message: String)
    deliver_first(target: DesktopInput)
}

// 内置厂商和离线模式直接使用随包镜像。自定义厂商只声明用户选中的目的地。
// 设置线和独立的构建线复用这份规则，构建线本身不接收密钥或联网授权。
fn studio_declaration(
    provider: String,
    authority: String,
    keyed: Bool,
) -> Result[String, String] {
    if provider.is_empty() or services().any(|service| service.id == provider) {
        return ok("")
    }
    if not provider.starts_with(
        "custom-",
    ) or provider.len() <= 7 or provider.len() > 64 or not provider.chars().all(
        |c| (c >= 'a' and c <= 'z') or (c >= '0' and c <= '9') or c == '-' or c == '_',
    ) {
        return err("自定义厂商编号无效。")
    }
    if authority.is_empty() or not authority.contains(":") or not authority.chars().all(
        |c| (
            c >= 'a'
            and c <= 'z'
        ) or (
            c >= '0'
            and c <= '9'
        ) or c == '-' or c == '.' or c == ':' or c == '[' or c == ']',
    ) {
        return err("需要明确的模型地址和端口。")
    }
    var declaration = "pack xide @0.1.0\nallow net \{json.encode(authority)}\n"
    if keyed {
        set declaration = "\{declaration}allow key \{json.encode(provider)}\n"
    }
    return ok(declaration)
}

fn studio_member(name: String) -> Bool {
    if name == "x.lock" {
        return true
    }
    if not name.ends_with(".x") or name.ends_with(
        "_test.x",
    ) or name.len() <= 2 or name.len() > 128 {
        return false
    }
    const stem = name.split(".")
    return stem.len() == 2 and stem[0].chars().all(
        |c| (c >= 'a' and c <= 'z') or (c >= '0' and c <= '9') or c == '_',
    )
}

/// 仅由可信桌面入口启动。输入是安装包内置源码，不读取用户项目。
/// 每个实例只在自己的空目录尝试一次。退出或取消后由宿主回收整个临时目录。
strand StudioBuild @1 {
    need workspace: fs.Folder@1
    need compiler: process.Program@1
    var used: Bool = false

    /// 构建专用主控。没有任意命令、额外参数、指定输出目录或包清单入口。
    /// provider: 设置中已核实的自定义厂商编号
    /// authority: 宿主确认的服务地址和端口
    /// keyed: 是否声明该厂商的凭据名称
    /// sources: 宿主从编译时内置资源提取的 X 模块与锁文件
    tool build(
        provider: String,
        authority: String,
        keyed: Bool,
        sources: Map[String, String],
    ) -> Result[String, String] uses fire {
        hold {
            if used {
                return err("此构建目录已使用。")
            }
            set used = true
        }
        const declaration = studio_declaration(
            provider: provider,
            authority: authority,
            keyed: keyed,
        )?
        if declaration.is_empty() {
            return err("无需为此厂商重新构建。")
        }
        if not sources.contains("x.lock") or not sources.contains("agent.x") {
            return err("缺少内置主控源码或锁文件。")
        }
        for name in sources.keys() {
            if not studio_member(name) {
                return err("主控源码名称无效。")
            }
        }
        const before = workspace.list("") else {
            return err("无法检查临时目录。")
        }
        if not before.is_empty() or not workspace.can_write() {
            return err("构建需要独立的空白可写目录。")
        }
        var files = sources
        files.insert(key: "x.pack", value: declaration)
        for name in files.keys() {
            const content = files.get(name) else {
                return err("内置主控文件不可读。")
            }
            const written = fire workspace.write(path: name, data: content.bytes())
                compensate none
            if not written.is_ok() {
                return err("无法写入主控构建文件。")
            }
        }
        const request = process.Call {
            args: ["build", ".", "--offline", "--locked", "--out", "out"],
            folder: some(workspace.place()),
            input: "".bytes(),
            limit: 2min,
        }
        const result = fire compiler.run(request)
            compensate none
        const output = result else {
            return err("主控编译失败，请检查编译器或权限。")
        }
        if not output.is_ok() {
            return err("无法为自定义厂商构建主控，请检查接口地址和编译器版本。")
        }
        const image = "out/xide.Studio.xs"
        const products = workspace.list("out") else {
            return err("无法读取编译产物。")
        }
        if not products.any(
            |product| product.path == image and not product.is_folder and product.size > 0,
        ) {
            return err("编译器未生成主控镜像。")
        }
        return ok(image)
    }
}

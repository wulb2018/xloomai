/// 授权页文案和与提供方核对的用途。prefix 仅用于查找旧决定。
pub record PermissionScope {
    kind: String
    purpose: String
    prefix: String
    title: String
    policy: String
    label: String
}

fn describe_scope(
    provider: String,
    app: String,
    address: String,
    model: String,
    path: String,
    program: String,
    server: String,
    method: String,
) -> Result[PermissionScope, String] {
    for field in [app, address, model, path] {
        if field.trim().is_empty() {
            return err("missing")
        }
    }
    var result = PermissionScope {
        kind: "",
        purpose: "",
        prefix: "",
        title: "",
        policy: "",
        label: "允许 7 天",
    }
    const who = "\{address} 的 \{model}"
    match provider {
        "local-directory-v1" => {
            set result.kind = "names"
            set result.title = "列出目录"
            set result.purpose = "向 \{who} 发送 \{path} 的本层文件和目录名称"
            set result.policy = "同一项目版本和模型可自动获取本层名称，不读取内容。“仅这次”按普通目录请求执行，包含大小和修改时间。"
        }
        "local-read-file-v1" => {
            set result.kind = "read"
            set result.title = "读取文件正文"
            set result.purpose = "向 \{who} 发送 \{path} 的文本内容"
            set result.policy = "请只选择自己控制且不含敏感信息的文件。同一项目版本和模型可读取该文件之后的修改，限 64 KiB 的 UTF-8 文本，最多发送 24000 字符。不能读取同目录其他文件。"
        }
        "local-write-file-v1" => {
            set result.kind = "write"
            set result.title = "改写文件"
            set result.purpose = "允许 \{who} 备份并改写 \{path}"
            set result.policy = "同一项目版本和模型可多次改写同一个文件，包括你之后的修改。每次先在同目录 X-Recovery 保存旧内容，备份失败不写入。新旧内容均限 64 KiB。请只授权自己独占的非敏感位置。"
        }
        "local-create-file-v1" => {
            set result.kind = "create"
            set result.title = "新建文件"
            set result.purpose = "允许 \{who} 在名称空缺时新建 \{path}"
            set result.policy = "仅在该名称空缺时新建文件，不能覆盖已有文件。文件被移走或删除后，同一项目版本和模型可以用不同内容重新创建，限 64 KiB。请只授权自己独占的非敏感位置。"
        }
        "local-tree-read-v1" => {
            set result.kind = "readTree"
            set result.title = "读取目录文本"
            set result.label = "允许目录读取 7 天"
            set result.policy = "允许读取并发送文件正文给模型，每份最多 24000 字符。不会授予写入权限。"
        }
        "local-tree-write-v1" => {
            set result.kind = "writeTree"
            set result.title = "新建或备份改写目录文本"
            set result.label = "允许目录写入 7 天"
            set result.policy = "允许新建文件，也允许反复改写已有文件，包括你以后修改的内容。每次改写先备份到 X-Recovery，备份失败不写入。不会授予读取正文的权限。"
        }
        "local-program-v1" => {
            set result.kind = "program"
            set result.title = "前台程序"
        }
        "local-command-v1" => {
            set result.kind = "command"
            set result.title = "前台命令"
        }
        "connector-tool-v1" => {
            if program.is_empty() or server.is_empty() or method.is_empty() {
                return err("missing")
            }
            set result.kind = "connector"
            set result.title = "核对工具"
            set result.label = "信任并允许 7 天"
            set result.prefix = "\{app} · \{who} 查询 \{server}/\{method} · \{program} · \{path} · "
            set result.policy = "仅限你已核实的独立、只读、非敏感程序。程序以当前用户权限运行，可读取部分系统环境。不要信任脚本、解释器或依赖可变文件的命令。"
        }
        _ => {
            return err("provider")
        }
    }
    if result.kind == "readTree" or result.kind == "writeTree" {
        set result.prefix = "\{address} · \{model} · \{result.title} · "
        set result.purpose = "\{result.prefix}\{path}"
        set result.policy = "范围包括 \{path} 及所有子目录中的普通 .txt 和 .md 文本，限 64 KiB。\{result.policy}\n仅限同一项目版本与模型，不含删除和执行。请只选择自己独占且不含敏感信息的目录。"
    }
    if result.kind == "command" or result.kind == "program" {
        if program.is_empty() {
            return err("missing")
        }
        set result.purpose = "向 \{who} 返回 \{program} 的前台结果，工作目录 \{path}"
        set result.policy = "只直接运行安装目录中此版本的程序，参数和目录固定，空环境和空输入，限 5 秒，不转后台。运行中停止也会撤销本项。"
    }
    return ok(result)
}
